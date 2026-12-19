//! `handforge author gate`: the content pipeline's gates, none of which use
//! AI (design D20). It runs, in order:
//!
//! 1. `scope`: the change touches only the challenges it writes and adds
//!    topics; catalog fields are unchanged; no reference-solution files.
//! 2. `harness`: this CLI supports every harness kind the challenges need.
//! 3. `lint`: 0 errors at `ready`.
//! 4. `oracle`: every core check passes against the declared oracle.
//! 5. `starter`: every core milestone fails against the unmodified starter.
//! 6. `render`: the diagrams and the brief and guide PDFs render.
//! 7. `bundle`: a dry-run content bundle builds.
//!
//! Each gate has a spoiler-free `summary` (counts, ids, gate names) for pull
//! request descriptions, and `problems` for the authoring agent's next attempt.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::Result;
use handforge_content::lint::{LintOptions, lint_loaded};
use handforge_content::load::{LoadedChallenge, load_track};
use handforge_content::render::typst::TypstError;
use handforge_content::scope::{self, FileChange, ScopeInput};
use handforge_harness::SUPPORTED_HARNESS_KINDS;
use serde::Serialize;

use super::diagrams::{DiagramError, render_challenge};
use super::oracle::{reference_root, run_oracle};
use super::starter::run_starter;
use crate::cli::GateArgs;
use crate::exit::{FAILED, refused};

const CONTENT_DIR: &str = "curriculum";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GateStatus {
    Pass,
    Fail,
    Skipped,
}

#[derive(Debug, Serialize)]
pub struct Gate {
    pub gate: &'static str,
    pub status: GateStatus,
    pub summary: String,
    pub problems: Vec<String>,
}

impl Gate {
    fn new(gate: &'static str) -> Gate {
        Gate {
            gate,
            status: GateStatus::Pass,
            summary: String::new(),
            problems: Vec::new(),
        }
    }

    fn fail(&mut self, problem: impl Into<String>) {
        self.status = GateStatus::Fail;
        self.problems.push(problem.into());
    }

    /// A missing tool: a failure in CI, a skip in `--local` runs.
    fn missing_tool(&mut self, local: bool, what: String) {
        if local {
            if self.status == GateStatus::Pass {
                self.status = GateStatus::Skipped;
            }
            self.problems.push(format!("skipped: {what}"));
        } else {
            self.fail(what);
        }
    }
}

#[derive(Debug, Serialize)]
pub struct GateReport {
    pub passed: bool,
    pub needs_maintainer: bool,
    pub local: bool,
    pub base: String,
    pub base_commit: String,
    pub challenges: Vec<String>,
    pub gates: Vec<Gate>,
}

fn git(repo: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Changed paths between `base` and the head (`HEAD`, or the working tree and
/// untracked files with `local`).
fn changes(repo: &Path, base: &str, local: bool) -> Result<Vec<FileChange>> {
    let mut args = vec!["diff", "--name-status", "--no-renames", "-z", base];
    if !local {
        args.push("HEAD");
    }
    let out = git(repo, &args).ok_or_else(|| refused(format!("`git diff {base}` failed")))?;
    let mut v = Vec::new();
    let mut fields = out.split('\0').filter(|s| !s.is_empty());
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        v.push(FileChange {
            path: path.to_string(),
            deleted: status.starts_with('D'),
        });
    }
    if local {
        let out =
            git(repo, &["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
        for p in out.split('\0').filter(|s| !s.is_empty()) {
            v.push(FileChange {
                path: p.to_string(),
                deleted: false,
            });
        }
    }
    v.sort();
    v.dedup();
    Ok(v)
}

struct Repo {
    root: PathBuf,
    base_commit: String,
    local: bool,
}

impl Repo {
    fn base_text(&self, path: &str) -> Option<String> {
        git(
            &self.root,
            &["show", &format!("{}:{path}", self.base_commit)],
        )
    }

    fn head_text(&self, path: &str) -> Option<String> {
        if self.local {
            std::fs::read_to_string(self.root.join(path)).ok()
        } else {
            git(&self.root, &["show", &format!("HEAD:{path}")])
        }
    }
}

fn track_id(repo: &Path) -> String {
    std::fs::read_to_string(repo.join(CONTENT_DIR).join("pipeline.toml"))
        .ok()
        .and_then(|t| handforge_content::pipeline::parse_config(&t).ok())
        .map(|c| c.track)
        .unwrap_or_else(|| "systems".to_string())
}

pub fn run(args: GateArgs) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let root = git(&cwd, &["rev-parse", "--show-toplevel"])
        .map(|s| PathBuf::from(s.trim()))
        .ok_or_else(|| {
            refused("`author gate` runs inside the handforge repository (a git checkout)")
        })?;
    let base_commit = git(&root, &["merge-base", &args.base, "HEAD"])
        .map(|s| s.trim().to_string())
        .ok_or_else(|| {
            refused(format!(
                "cannot find the merge base of `{}` and HEAD; fetch it (`git fetch origin main`) or pass --base",
                args.base
            ))
        })?;
    let repo = Repo {
        root: root.clone(),
        base_commit: base_commit.clone(),
        local: args.local,
    };
    let track = track_id(&root);
    let track_root = root.join(CONTENT_DIR).join(&track);
    let changed = changes(&root, &base_commit, args.local)?;

    // 1. Scope.
    let mut input = ScopeInput {
        content_dir: CONTENT_DIR.to_string(),
        track: track.clone(),
        changes: changed.clone(),
        expected: args.challenge.clone(),
        ..ScopeInput::default()
    };
    let prefix = format!("{CONTENT_DIR}/{track}/challenges/");
    let mut touched: Vec<String> = changed
        .iter()
        .filter_map(|c| c.path.strip_prefix(&prefix))
        .filter_map(|r| r.split('/').next())
        .map(str::to_owned)
        .collect();
    touched.dedup();
    for id in &touched {
        let path = format!("{prefix}{id}/challenge.toml");
        if let Some(t) = repo.base_text(&path) {
            input.base_manifests.insert(id.clone(), t);
        }
        if let Some(t) = repo.head_text(&path) {
            input.head_manifests.insert(id.clone(), t);
        }
    }
    let topics = format!("{CONTENT_DIR}/{track}/topics.toml");
    input.base_topics = repo.base_text(&topics);
    input.head_topics = repo.head_text(&topics);
    for c in changed.iter().filter(|c| !c.deleted) {
        if let Some(t) = repo.head_text(&c.path) {
            input.head_texts.insert(c.path.clone(), t);
        }
    }
    let scope_report = scope::check(&input);
    let mut g = Gate::new("scope");
    for p in &scope_report.problems {
        g.fail(format!("{} {}: {}", p.rule, p.path, p.message));
    }
    if scope_report.challenges.is_empty() {
        g.fail("no-challenge: the change writes no challenge");
    }
    g.summary = format!(
        "{} challenge{}, {} changed file{}, {} problem{}",
        scope_report.challenges.len(),
        plural(scope_report.challenges.len()),
        changed.len(),
        plural(changed.len()),
        scope_report.problems.len(),
        plural(scope_report.problems.len())
    );
    let mut gates = vec![g];
    let ids = scope_report.challenges.clone();

    let loaded = load_track(&track_root);
    let written: Vec<&LoadedChallenge> = ids.iter().filter_map(|id| loaded.get(id)).collect();

    // 2. Harness kinds.
    let mut g = Gate::new("harness");
    let mut kinds: Vec<&str> = Vec::new();
    for ch in &written {
        for k in &ch.manifest.harness {
            if !SUPPORTED_HARNESS_KINDS.contains(&k.as_str()) {
                g.fail(format!(
                    "`{}` needs the harness kind `{k}`, which this handforge does not support",
                    ch.manifest.id
                ));
            }
            if !kinds.contains(&k.as_str()) {
                kinds.push(k);
            }
        }
    }
    g.summary = if kinds.is_empty() {
        "no harness kinds declared".into()
    } else {
        kinds.join(", ")
    };
    gates.push(g);

    // 3. Lint at ready.
    let mut g = Gate::new("lint");
    let report = lint_loaded(
        &loaded,
        &LintOptions {
            as_ready: true,
            only: Some(ids.clone()),
        },
    );
    for f in report
        .findings
        .iter()
        .filter(|f| f.severity == handforge_content::lint::Severity::Error)
    {
        g.fail(f.display(&root));
    }
    g.summary = format!(
        "{} error{}, {} warning{} at ready",
        report.errors(),
        plural(report.errors()),
        report.warnings(),
        plural(report.warnings())
    );
    if !loaded.is_usable() {
        g.fail("the track does not load");
    }
    gates.push(g);

    let mut log = std::io::stderr();
    // The reference layout is `<reference>/<track id>/<challenge id>/`.
    let track_manifest_id = loaded
        .track
        .as_ref()
        .map(|t| t.id.clone())
        .unwrap_or_else(|| track.clone());
    let reference = reference_root(args.reference.as_deref(), &root);
    let mut details: Vec<handforge_harness::CheckReport> = Vec::new();

    // 4. Oracle.
    let mut g = Gate::new("oracle");
    let mut summaries = Vec::new();
    for ch in &written {
        let run = run_oracle(&track_manifest_id, ch, &reference, &mut log)?;
        summaries.push(format!("{} {}", ch.manifest.id, run.summary()));
        for p in &run.problems {
            g.fail(format!("{}: {p}", ch.manifest.id));
        }
        for f in &run.failed {
            g.fail(format!(
                "{}: core case {f} fails against the oracle",
                ch.manifest.id
            ));
        }
        if run.cases_total == 0 && run.problems.is_empty() {
            g.fail(format!("{}: no core cases ran", ch.manifest.id));
        }
        details.extend(run.reports);
    }
    g.summary = summaries.join("; ");
    gates.push(g);

    // 5. Starter negative.
    let mut g = Gate::new("starter");
    let mut summaries = Vec::new();
    for ch in &written {
        for lang in ch.manifest.languages.keys() {
            let run = run_starter(ch, lang, &mut log)?;
            summaries.push(format!("{} {}", ch.manifest.id, run.summary()));
            for p in &run.problems {
                g.fail(format!("{} ({lang}): {p}", ch.manifest.id));
            }
            for m in &run.vacuous {
                g.fail(format!(
                    "{} ({lang}): the checks for milestone {m} all pass against the unmodified starter, so they don't verify anything",
                    ch.manifest.id
                ));
            }
        }
    }
    g.summary = summaries.join("; ");
    gates.push(g);

    // 6. Diagrams and PDFs.
    let mut g = Gate::new("render");
    let tmp = tempfile::tempdir()?;
    let (mut diagrams, mut pdfs) = (0usize, 0usize);
    for ch in &written {
        let (ok, errors) = render_challenge(ch, Some(tmp.path()));
        diagrams += ok;
        for (src, e) in errors {
            let shown = handforge_content::lint::display_path(&src, &root);
            match e {
                DiagramError::NotInstalled { .. } => {
                    g.missing_tool(args.local, format!("{shown}: {e}"))
                }
                DiagramError::Failed(m) => g.fail(format!("{shown}: {m}")),
            }
        }
        let week = loaded
            .week_of(&ch.manifest.id)
            .and_then(|w| u32::try_from(w).ok());
        for (doc, title) in [("brief", "Brief"), ("guide", "Guide")] {
            let out = tmp.path().join(&ch.manifest.id).join(format!("{doc}.pdf"));
            match crate::docs::render_pdf(ch, doc, title, week, &out) {
                Ok(_) => pdfs += 1,
                Err(TypstError::NotInstalled) => {
                    g.missing_tool(
                        args.local,
                        format!("{}: {}", ch.manifest.id, TypstError::NotInstalled),
                    );
                }
                Err(e) => g.fail(format!("{} {doc}.md: {e}", ch.manifest.id)),
            }
        }
    }
    g.summary = format!(
        "{pdfs} PDF{}, {diagrams} diagram{}",
        plural(pdfs),
        plural(diagrams)
    );
    gates.push(g);

    // 7. Dry-run bundle.
    let mut g = Gate::new("bundle");
    let out = tmp.path().join("bundle");
    match handforge_content::bundle::build(&root.join(CONTENT_DIR), "0.0.0", &out) {
        Ok(b) => g.summary = format!("dry-run bundle built ({} files)", b.manifest.files.len()),
        Err(e) => {
            g.summary = "the dry-run bundle failed".into();
            g.fail(e);
        }
    }
    gates.push(g);

    let passed = gates.iter().all(|g| match g.status {
        GateStatus::Pass => true,
        GateStatus::Skipped => args.local,
        GateStatus::Fail => false,
    });
    let report = GateReport {
        passed,
        needs_maintainer: scope_report.needs_maintainer,
        local: args.local,
        base: args.base.clone(),
        base_commit,
        challenges: ids,
        gates,
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_report(&report);
        if args.details {
            let mut out = std::io::stdout();
            for r in details.iter().filter(|r| !r.passed()) {
                r.render_text(&mut out)?;
            }
        }
    }
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(FAILED)
    })
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn print_report(r: &GateReport) {
    let ids = if r.challenges.is_empty() {
        "no challenge".to_string()
    } else {
        r.challenges.join(", ")
    };
    println!(
        "gates for {ids} (base {} @ {})",
        r.base,
        &r.base_commit[..r.base_commit.len().min(7)]
    );
    for g in &r.gates {
        let status = match g.status {
            GateStatus::Pass => "pass",
            GateStatus::Fail => "FAIL",
            GateStatus::Skipped => "skipped",
        };
        println!("  {:<8} {:<7}  {}", g.gate, status, g.summary);
        for p in &g.problems {
            println!("             - {p}");
        }
    }
    let failed: Vec<&str> = r
        .gates
        .iter()
        .filter(|g| g.status == GateStatus::Fail)
        .map(|g| g.gate)
        .collect();
    if r.passed {
        println!("every gate passed");
    } else {
        println!("gates failed: {}", failed.join(", "));
    }
    if r.needs_maintainer {
        println!("this change touches files outside the content paths: it needs a maintainer");
    }
}
