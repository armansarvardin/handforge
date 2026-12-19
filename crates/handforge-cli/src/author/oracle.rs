//! `handforge author oracle <id>`: run a challenge's core checks against its
//! declared oracle, either a widely available external implementation or the
//! reference solution in the private `handforge-reference` checkout.
//!
//! Output names milestones and case ids only. `--details` prints the full
//! failure reports, which quote check content; maintainers who are also
//! learners should leave it off.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use handforge_content::load::{LoadedChallenge, load_track};
use handforge_core::model::{ChallengeManifest, LanguageSpec, Oracle, Status};
use handforge_harness::{
    CaseStatus, ChallengeTarget, CheckReport, CheckRequest, RunStatus, load_check_file, run_checks,
};
use serde::Serialize;

use crate::cli::OracleArgs;
use crate::exit::{FAILED, refused, usage};

/// The environment variable naming the `handforge-reference` checkout.
pub const REFERENCE_ENV: &str = "HANDFORGE_REFERENCE";

/// The result of running the core checks against the oracle.
#[derive(Debug, Default, Serialize)]
pub struct OracleRun {
    pub challenge: String,
    /// `external (jq)`, `reference`, or `external (gzip) + reference`.
    pub oracle: String,
    pub cases_passed: u32,
    pub cases_total: u32,
    /// `milestone/case` ids of failed core cases.
    pub failed: Vec<String>,
    /// Setup problems: a missing tool or checkout, a build failure.
    pub problems: Vec<String>,
    #[serde(skip)]
    pub reports: Vec<CheckReport>,
}

impl OracleRun {
    pub fn passed(&self) -> bool {
        self.problems.is_empty() && self.failed.is_empty() && self.cases_total > 0
    }

    pub fn summary(&self) -> String {
        let mut s = format!(
            "{}: {}/{} core cases passed",
            self.oracle, self.cases_passed, self.cases_total
        );
        if !self.problems.is_empty() {
            s.push_str(&format!(
                " ({} setup problem{})",
                self.problems.len(),
                plural(self.problems.len())
            ));
        }
        s
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The reference checkout: `--reference`, then `HANDFORGE_REFERENCE`, then
/// `../handforge-reference` next to the repository.
pub fn reference_root(arg: Option<&Path>, repo_root: &Path) -> PathBuf {
    if let Some(p) = arg {
        return p.to_path_buf();
    }
    if let Some(p) = std::env::var_os(REFERENCE_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    repo_root.join("..").join("handforge-reference")
}

fn on_path(exe: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| d.join(exe).is_file())
}

/// Splits `reference_for` into milestone ids and case ids (`case` or `m3/case`).
fn split_reference_for(m: &ChallengeManifest, ids: &[String]) -> (Vec<String>, Vec<String>) {
    let (ms, cases): (Vec<&String>, Vec<&String>) =
        ids.iter().partition(|i| m.milestone(i).is_some());
    (
        ms.into_iter().cloned().collect(),
        cases.into_iter().cloned().collect(),
    )
}

fn case_selected(milestone: &str, case: &str, ids: &[String]) -> bool {
    ids.iter()
        .any(|i| i == case || *i == format!("{milestone}/{case}"))
}

/// Adds a report's core target cases to `run`. `count` decides which cases
/// count toward this oracle.
fn tally(run: &mut OracleRun, r: &CheckReport, count: &dyn Fn(&str, &str) -> bool) {
    match r.status {
        RunStatus::BuildFailed => run.problems.push(format!(
            "the {} oracle did not build: {}",
            r.language,
            r.build
                .as_ref()
                .map(|b| b.message.clone())
                .unwrap_or_default()
        )),
        RunStatus::PolicyViolation => run.problems.push(format!(
            "the {} oracle violates the dependency policy",
            r.language
        )),
        _ => {}
    }
    for m in &r.milestones {
        for c in &m.cases {
            if !count(&m.milestone, &c.id) {
                continue;
            }
            run.cases_total += 1;
            if c.status == CaseStatus::Pass {
                run.cases_passed += 1;
            } else {
                run.failed.push(format!("{}/{}", m.milestone, c.id));
            }
        }
    }
}

fn check(req: &CheckRequest, out: &mut dyn Write) -> Result<CheckReport> {
    run_checks(req, out).map_err(|e| {
        refused(format!(
            "content error in `{}`: {e}",
            req.target.manifest.id
        ))
    })
}

/// Runs `ch`'s core checks against its oracle. Build output goes to `out`.
pub fn run_oracle(
    track_id: &str,
    ch: &LoadedChallenge,
    reference: &Path,
    out: &mut dyn Write,
) -> Result<OracleRun> {
    let m = &ch.manifest;
    let mut run = OracleRun {
        challenge: m.id.clone(),
        ..OracleRun::default()
    };
    let core: Vec<String> = m.core_milestones().map(|x| x.id.clone()).collect();
    let Some(oracle) = &m.oracle else {
        run.oracle = "none".into();
        run.problems.push(format!("`{}` declares no oracle", m.id));
        return Ok(run);
    };
    match oracle {
        Oracle::Reference => {
            run.oracle = "reference".into();
            run_reference(track_id, ch, reference, &core, &|_, _| true, &mut run, out)?;
        }
        Oracle::External {
            command,
            requires,
            reference_for,
            server,
        } => {
            let first = requires.first().cloned().unwrap_or_else(|| {
                command
                    .split_whitespace()
                    .next()
                    .unwrap_or("command")
                    .to_string()
            });
            run.oracle = format!("external ({first})");
            for exe in requires {
                if !on_path(exe) {
                    run.problems.push(format!(
                        "`{exe}` is not installed; the external oracle needs it on PATH"
                    ));
                }
            }
            let (ref_milestones, ref_cases) = split_reference_for(m, reference_for);
            let external: Vec<String> = core
                .iter()
                .filter(|x| !ref_milestones.contains(x))
                .cloned()
                .collect();
            if run.problems.is_empty() && !external.is_empty() {
                run_external(
                    ch,
                    command,
                    server.as_deref(),
                    &external,
                    &ref_cases,
                    &mut run,
                    out,
                )?;
            }
            // Whole milestones proven by the reference, plus every external
            // milestone when single cases are (only those cases count there).
            let by_reference: Vec<String> = core
                .iter()
                .filter(|x| ref_milestones.contains(x) || !ref_cases.is_empty())
                .cloned()
                .collect();
            if !by_reference.is_empty() {
                run.oracle.push_str(" + reference");
                let count = |ms: &str, case: &str| {
                    ref_milestones.iter().any(|r| r == ms) || case_selected(ms, case, &ref_cases)
                };
                run_reference(
                    track_id,
                    ch,
                    reference,
                    &by_reference,
                    &count,
                    &mut run,
                    out,
                )?;
            }
        }
    }
    Ok(run)
}

fn run_external(
    ch: &LoadedChallenge,
    command: &str,
    server: Option<&str>,
    milestones: &[String],
    skip_cases: &[String],
    run: &mut OracleRun,
    out: &mut dyn Write,
) -> Result<()> {
    let m = &ch.manifest;
    let fixtures =
        std::path::absolute(ch.dir.join("fixtures")).unwrap_or_else(|_| ch.dir.join("fixtures"));
    let fixtures = fixtures.display().to_string();
    let scratch = tempfile::tempdir()?;
    // Group milestones by whether their checks start a server, so a server
    // command can replace the program for server suites.
    let mut groups: BTreeMap<bool, Vec<String>> = BTreeMap::new();
    for id in milestones {
        let ms = m.milestone(id).expect("core milestone exists");
        let file = load_check_file(&ch.dir, &ms.checks)
            .map_err(|e| refused(format!("content error in `{}`: {e}", m.id)))?;
        groups
            .entry(file.server.is_some())
            .or_default()
            .push(id.clone());
    }
    for (is_server, ids) in groups {
        let run_cmd = match (is_server, server) {
            (true, Some(server)) => {
                let script = format!(
                    "exec {}",
                    server
                        .replace("{port}", "\"$PORT\"")
                        .replace("{fixtures}", &fixtures)
                );
                format!("sh -c {} handforge-oracle", shell_words::quote(&script))
            }
            _ => command.replace("{fixtures}", &fixtures),
        };
        let mut manifest = m.clone();
        manifest.languages = BTreeMap::from([(
            "oracle".to_string(),
            LanguageSpec {
                build: "true".into(),
                run: run_cmd,
                bin: None,
                deps: None,
            },
        )]);
        let target = ChallengeTarget::new(&ch.dir, manifest, ids);
        let req = CheckRequest::new(scratch.path(), target, "oracle");
        let report = check(&req, out)?;
        tally(run, &report, &|ms, case| {
            !case_selected(ms, case, skip_cases)
        });
        run.reports.push(report);
    }
    Ok(())
}

fn run_reference(
    track_id: &str,
    ch: &LoadedChallenge,
    reference: &Path,
    milestones: &[String],
    count: &dyn Fn(&str, &str) -> bool,
    run: &mut OracleRun,
    out: &mut dyn Write,
) -> Result<()> {
    let m = &ch.manifest;
    let dir = reference.join(track_id).join(&m.id);
    if !dir.is_dir() {
        run.problems.push(format!(
            "the reference solution is missing: {} does not exist (check out handforge-reference there, or pass --reference)",
            dir.display()
        ));
        return Ok(());
    }
    let language = if m.languages.contains_key("rust") {
        "rust".to_string()
    } else if let Some(l) = m.languages.keys().next() {
        l.clone()
    } else {
        run.problems.push(format!(
            "`{}` declares no language to build the reference with",
            m.id
        ));
        return Ok(());
    };
    let target = ChallengeTarget::new(&ch.dir, m.clone(), milestones.to_vec());
    let mut req = CheckRequest::new(&dir, target, &language);
    req.challenges_root = Some(reference.join(track_id));
    let report = check(&req, out)?;
    tally(run, &report, count);
    run.reports.push(report);
    Ok(())
}

/// `handforge author oracle <id>` and `handforge author oracle --ready`.
pub fn run(args: OracleArgs) -> Result<ExitCode> {
    let root = match args.track {
        Some(t) => t,
        None => super::default_track()?,
    };
    let loaded = load_track(&root);
    if !loaded.is_usable() {
        return Err(refused(format!(
            "the track at {} does not load; run `handforge author lint`",
            root.display()
        )));
    }
    let selected: Vec<_> = match &args.id {
        Some(id) => match loaded.get(id) {
            Some(ch) => vec![ch],
            None => {
                return Err(usage(format!(
                    "`{id}` is not a challenge in {}",
                    root.display()
                )));
            }
        },
        None => loaded
            .challenges
            .iter()
            .filter(|c| c.manifest.status == Status::Ready)
            .collect(),
    };
    let track_id = loaded
        .track
        .as_ref()
        .map(|t| t.id.clone())
        .unwrap_or_default();
    let repo_root = super::repo_root_of(&root);
    let reference = reference_root(args.reference.as_deref(), &repo_root);
    let mut err = std::io::stderr();
    let mut runs = Vec::with_capacity(selected.len());
    for ch in selected {
        runs.push(run_oracle(&track_id, ch, &reference, &mut err)?);
    }
    let passed = runs.iter().all(OracleRun::passed);
    if args.json {
        if args.id.is_some() {
            println!("{}", serde_json::to_string_pretty(&runs[0])?);
        } else {
            println!("{}", serde_json::to_string_pretty(&runs)?);
        }
    } else if runs.is_empty() {
        println!("no ready challenges in {}", root.display());
    } else {
        for run in &runs {
            print_run(run, args.details)?;
        }
        if args.id.is_none() {
            let ok = runs.iter().filter(|r| r.passed()).count();
            println!("{ok}/{} ready challenges pass their oracle", runs.len());
        }
    }
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(FAILED)
    })
}

pub fn print_run(run: &OracleRun, details: bool) -> Result<()> {
    for p in &run.problems {
        println!("problem: {p}");
    }
    for f in &run.failed {
        println!("failed: {f}");
    }
    if details {
        let mut out = std::io::stdout();
        for r in &run.reports {
            r.render_text(&mut out)?;
        }
    }
    println!(
        "oracle {} `{}`: {}",
        if run.passed() {
            "passed for"
        } else {
            "failed for"
        },
        run.challenge,
        run.summary()
    );
    Ok(())
}
