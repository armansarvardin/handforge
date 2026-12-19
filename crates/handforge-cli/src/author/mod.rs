//! `handforge author …`: tools for curriculum authors.

mod diagrams;
mod gate;
mod oracle;
mod plan;
mod prbody;
mod starter;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use handforge_content::lint::{LintOptions, is_kebab_id, lint_loaded};
use handforge_content::load::load_track;
use handforge_content::scaffold::scaffold_challenge;
use handforge_core::model::Status;

use crate::cli::{AuthorCommand, BundleArgs, LintArgs, NewArgs, RenderArgs};
use crate::exit::{refused, usage};
use handforge_content::lint::HARNESS_KINDS;
use handforge_harness::SUPPORTED_HARNESS_KINDS;

pub fn run(cmd: AuthorCommand) -> Result<ExitCode> {
    match cmd {
        AuthorCommand::Lint(args) => lint(args),
        AuthorCommand::New(args) => new(args),
        AuthorCommand::Bundle(args) => bundle(args),
        AuthorCommand::Render(args) => render(args),
        AuthorCommand::Capabilities(args) => capabilities(args.json),
        AuthorCommand::Plan(args) => plan::run(args),
        AuthorCommand::Oracle(args) => oracle::run(args),
        AuthorCommand::Diagrams(args) => diagrams::run(args),
        AuthorCommand::Gate(args) => gate::run(args),
        AuthorCommand::VerifyReview(args) => verify_review(args),
        AuthorCommand::PrBody(args) => prbody::run(args),
    }
}

/// The default track: the current directory if it is a track, else `curriculum/systems`.
fn default_track() -> Result<PathBuf> {
    if Path::new("track.toml").is_file() {
        return Ok(PathBuf::from("."));
    }
    let systems = PathBuf::from("curriculum/systems");
    if systems.join("track.toml").is_file() {
        return Ok(systems);
    }
    Err(usage(
        "no track found: pass a track directory (one containing track.toml), or run from a track or the repository root",
    ))
}

/// What a lint path points at.
struct Target {
    root: PathBuf,
    only: Option<String>,
}

fn resolve_lint_target(path: Option<PathBuf>) -> Result<Target> {
    let Some(path) = path else {
        return Ok(Target {
            root: default_track()?,
            only: None,
        });
    };
    if !path.exists() {
        return Err(usage(format!("{} does not exist", path.display())));
    }
    if path.join("track.toml").is_file() {
        return Ok(Target {
            root: path,
            only: None,
        });
    }
    if path.join("challenge.toml").is_file() {
        // `<track>/challenges/<id>`: lint the track, report only this challenge.
        let root = path.parent().and_then(Path::parent).map(Path::to_path_buf);
        if let Some(root) = root.filter(|r| r.join("track.toml").is_file()) {
            let text = std::fs::read_to_string(path.join("challenge.toml"))?;
            let id = toml::from_str::<toml::Table>(&text)
                .ok()
                .and_then(|t| t.get("id").and_then(|v| v.as_str()).map(str::to_owned))
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()));
            return Ok(Target { root, only: id });
        }
    }
    Err(usage(format!(
        "{} is not a track (no track.toml) or a challenge directory inside one",
        path.display()
    )))
}

fn lint(args: LintArgs) -> Result<ExitCode> {
    let target = resolve_lint_target(args.path)?;
    let loaded = load_track(&target.root);
    let opts = LintOptions {
        as_ready: args.as_ready,
        only: target.only.clone().map(|id| vec![id]),
    };
    let report = lint_loaded(&loaded, &opts);
    let base = std::env::current_dir().unwrap_or_default();

    let mut counts = [0usize; 3];
    for ch in loaded
        .challenges
        .iter()
        .filter(|c| report.checked.contains(&c.manifest.id))
    {
        let i = match ch.manifest.status {
            Status::Ready => 0,
            Status::Draft => 1,
            Status::Planned => 2,
        };
        counts[i] += 1;
    }
    let n = report.checked.len();
    let summary = format!(
        "checked {n} challenge{} in {} ({} ready, {} draft, {} planned): {} error{}, {} warning{}",
        if n == 1 { "" } else { "s" },
        target.root.display(),
        counts[0],
        counts[1],
        counts[2],
        report.errors(),
        if report.errors() == 1 { "" } else { "s" },
        report.warnings(),
        if report.warnings() == 1 { "" } else { "s" },
    );

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report.to_json(&base))?);
        eprintln!("{summary}");
    } else {
        for f in &report.findings {
            println!("{}", f.display(&base));
        }
        println!("{summary}");
    }
    Ok(if report.errors() > 0 {
        ExitCode::from(crate::exit::FAILED)
    } else {
        ExitCode::SUCCESS
    })
}

fn new(args: NewArgs) -> Result<ExitCode> {
    if !is_kebab_id(&args.id) {
        return Err(usage(format!(
            "challenge id `{}` must be kebab-case, like `http-server`",
            args.id
        )));
    }
    let root = match args.track {
        Some(t) if t.join("track.toml").is_file() => t,
        Some(t) => {
            return Err(usage(format!(
                "{} is not a track (no track.toml)",
                t.display()
            )));
        }
        None => default_track()?,
    };
    let dir = root.join("challenges").join(&args.id);
    if dir.exists() {
        return Err(refused(format!(
            "{} already exists; refusing to overwrite it",
            dir.display()
        )));
    }
    let dir = scaffold_challenge(&root, &args.id).map_err(refused)?;
    println!("created draft challenge {}", dir.display());
    println!(
        "next: add `{}` to a tier in {}, then run `handforge author lint`",
        args.id,
        root.join("track.toml").display()
    );
    Ok(ExitCode::SUCCESS)
}

fn bundle(args: BundleArgs) -> Result<ExitCode> {
    use handforge_content::bundle;
    let root = args.path.unwrap_or_else(|| PathBuf::from("curriculum"));
    if !root.is_dir() {
        return Err(usage(format!("{} does not exist", root.display())));
    }
    let version = args
        .content_version
        .trim_start_matches("content-v")
        .trim_start_matches('v')
        .to_string();
    if bundle::parse_version(&version).is_none() {
        return Err(usage(format!(
            "--content-version `{}` must look like 1.2.3",
            args.content_version
        )));
    }
    let tracks = bundle::track_dirs(&root).map_err(usage)?;
    let base = std::env::current_dir().unwrap_or_default();
    let mut errors = 0;
    for (_, dir) in &tracks {
        let report = lint_loaded(&load_track(dir), &LintOptions::default());
        for f in report
            .findings
            .iter()
            .filter(|f| f.severity == handforge_content::lint::Severity::Error)
        {
            println!("{}", f.display(&base));
        }
        errors += report.errors();
    }
    if errors > 0 {
        return Err(refused(format!(
            "{errors} lint error(s); no bundle was written. Fix them with `handforge author lint`"
        )));
    }
    let built = bundle::build(&root, &version, &args.out).map_err(refused)?;
    println!(
        "wrote {} ({} files, schema {}) and {}",
        built.tarball.display(),
        built.manifest.files.len(),
        built.manifest.schema,
        built.index.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn render(args: RenderArgs) -> Result<ExitCode> {
    use handforge_content::render::typst::{TypstError, find_typst};
    let target = resolve_lint_target(args.path)?;
    if find_typst().is_none() {
        return Err(refused(format!(
            "{}; install it and run `handforge author render` again",
            TypstError::NotInstalled
        )));
    }
    let loaded = load_track(&target.root);
    if !loaded.is_usable() {
        return Err(refused(format!(
            "{} cannot be loaded; run `handforge author lint` first",
            target.root.display()
        )));
    }
    let selected: Vec<_> = loaded
        .challenges
        .iter()
        .filter(|c| target.only.as_ref().is_none_or(|id| *id == c.manifest.id))
        .collect();
    if let (Some(id), Some(ch)) = (&target.only, selected.first())
        && ch.manifest.status != Status::Ready
    {
        return Err(refused(format!(
            "`{id}` is {}; only ready challenges get PDFs",
            ch.manifest.status.as_str()
        )));
    }
    let base = std::env::current_dir().unwrap_or_default();
    let (mut pdfs, mut warned, mut failed) = (0usize, 0usize, 0usize);
    for ch in selected
        .into_iter()
        .filter(|c| c.manifest.status == Status::Ready)
    {
        let id = &ch.manifest.id;
        let week = loaded.week_of(id).and_then(|w| u32::try_from(w).ok());
        for (doc, title) in [("brief", "Brief"), ("guide", "Guide")] {
            let out = match &args.out {
                Some(dir) => dir.join(id).join(format!("{doc}.pdf")),
                None => ch.dir.join(format!("{doc}.pdf")),
            };
            let shown = handforge_content::lint::display_path(&out, &base);
            match crate::docs::render_pdf(ch, doc, title, week, &out) {
                Ok(warnings) => {
                    pdfs += 1;
                    if warnings.trim().is_empty() {
                        println!("rendered {shown}");
                    } else {
                        warned += 1;
                        println!("rendered {shown} with warnings:");
                        eprintln!("{}", warnings.trim_end());
                    }
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("error: {id}/{doc}.md: {e}");
                }
            }
        }
    }
    println!(
        "rendered {pdfs} PDF{}: {failed} failed, {warned} with warnings",
        if pdfs == 1 { "" } else { "s" }
    );
    if failed > 0 || (args.deny_warnings && warned > 0) {
        return Ok(ExitCode::from(crate::exit::FAILED));
    }
    Ok(ExitCode::SUCCESS)
}

/// `handforge author capabilities`: the harness kinds this CLI can run, and the
/// known kinds it can't run yet.
fn capabilities(json: bool) -> Result<ExitCode> {
    let unsupported: Vec<&str> = HARNESS_KINDS
        .iter()
        .copied()
        .filter(|k| !SUPPORTED_HARNESS_KINDS.contains(k))
        .collect();
    if json {
        let doc = serde_json::json!({
            "handforge_version": env!("CARGO_PKG_VERSION"),
            "supported": SUPPORTED_HARNESS_KINDS,
            "unsupported": unsupported,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        println!(
            "supported harness kinds: {}",
            SUPPORTED_HARNESS_KINDS.join(", ")
        );
        if !unsupported.is_empty() {
            println!("not supported yet: {}", unsupported.join(", "));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The repository root of a track: the parent of `curriculum/`, else the git
/// top level, else the current directory.
fn repo_root_of(track_root: &Path) -> PathBuf {
    let abs = std::path::absolute(track_root).unwrap_or_else(|_| track_root.to_path_buf());
    if let Some(content) = abs.parent()
        && content.file_name().is_some_and(|n| n == "curriculum")
        && let Some(repo) = content.parent()
    {
        return repo.to_path_buf();
    }
    std::process::Command::new("git")
        .arg("-C")
        .arg(&abs)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// `handforge author verify-review <file>`: exit 0 only for a valid passing
/// verdict. Prints counts and scores, never issue text.
fn verify_review(args: crate::cli::VerifyReviewArgs) -> Result<ExitCode> {
    use handforge_content::verdict::check;
    let text = std::fs::read_to_string(&args.file)
        .map_err(|e| refused(format!("cannot read {}: {e}", args.file.display())))?;
    let c = check(&text, args.challenge.as_deref());
    if args.json {
        println!("{}", serde_json::to_string_pretty(&c)?);
    } else if !c.valid {
        println!(
            "malformed review verdict in {}; the review counts as failed:",
            args.file.display()
        );
        for e in &c.errors {
            println!("  - {e}");
        }
    } else {
        let id = c.challenge.as_deref().unwrap_or("?");
        let low = c.scores.values().min().copied().unwrap_or(0);
        println!(
            "review verdict for `{id}`: {} (lowest score {low}, {} issue{}, {} blocker{})",
            c.verdict,
            c.issues,
            if c.issues == 1 { "" } else { "s" },
            c.blockers,
            if c.blockers == 1 { "" } else { "s" },
        );
    }
    Ok(if c.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(crate::exit::FAILED)
    })
}
