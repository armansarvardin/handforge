//! `handforge guard install | status [--json] | hook`.
//!
//! These commands need only the workspace and the progress log (to find the
//! started challenge repositories), not the content, so they keep working
//! when no content is installed.

use std::process::ExitCode;

use anyhow::{Result, anyhow};
use handforge_core::ports::ProgressStore;
use handforge_core::progress::Progress;

use crate::cli::{Global, GuardCommand};
use crate::guard::{self, FileState, IntegrityReport};
use crate::store::FileStore;
use crate::workspace::{self, Workspace};

pub fn run(g: &Global, cmd: GuardCommand) -> Result<ExitCode> {
    match cmd {
        GuardCommand::Install => install(g),
        GuardCommand::Status(a) => status(g, a.json),
        GuardCommand::Hook => guard::hook::run(),
    }
}

/// The workspace and its progress, without loading content.
pub fn open(g: &Global) -> Result<(Workspace, Progress)> {
    let cwd = std::env::current_dir()?;
    let root = workspace::discover(g.workspace.as_deref(), &cwd)?;
    let ws = workspace::load(&root)?;
    let log = FileStore::in_workspace(&root)
        .load()
        .map_err(|e| anyhow!(e.0))?;
    Ok((ws, Progress::from_events(&log.events)))
}

fn install(g: &Global) -> Result<ExitCode> {
    let (ws, progress) = open(g)?;
    let level = ws.config.guard;
    let changes = guard::install_workspace(&ws.root, level)?;
    if changes.is_empty() {
        println!(
            "guard files for level {} are already in place",
            level.as_str()
        );
    }
    for p in &changes.written {
        println!("wrote    {p}");
    }
    for p in &changes.removed {
        println!("removed  {p} (not used by level {})", level.as_str());
    }
    for p in &changes.kept {
        println!(
            "kept     {p} (not used by level {}, but you edited it; delete it yourself if you want)",
            level.as_str()
        );
    }
    if !changes.is_empty() {
        println!("level {} applied to the workspace", level.as_str());
    }
    let report = guard::integrity(&ws, &progress);
    let stale: Vec<&str> = report
        .locations
        .iter()
        .filter(|l| l.kind == "challenge" && l.problems().next().is_some())
        .map(|l| l.dir.as_str())
        .collect();
    if !stale.is_empty() {
        println!(
            "note: challenge repositories keep their own copies; run `handforge repo guard` in {}",
            stale.join(", ")
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn status(g: &Global, json: bool) -> Result<ExitCode> {
    let (ws, progress) = open(g)?;
    let report = guard::integrity(&ws, &progress);
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_report(&report);
    }
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(crate::exit::FAILED)
    })
}

fn print_report(report: &IntegrityReport) {
    println!("{}", report.status_line());
    for l in &report.locations {
        let name = if l.kind == "workspace" {
            "workspace".to_string()
        } else {
            l.dir.clone()
        };
        let bad: Vec<_> = l.problems().collect();
        if bad.is_empty() {
            println!("  ✓ {name} ({} files intact)", l.files.len());
            continue;
        }
        println!("  ✗ {name}");
        for f in bad {
            let what = match f.state {
                FileState::Missing => "missing",
                FileState::Modified => "modified",
                FileState::Ok => continue,
            };
            println!("      {} {what}", f.path);
        }
    }
    if let Some(w) = report.warning() {
        println!("{w}");
    }
}
