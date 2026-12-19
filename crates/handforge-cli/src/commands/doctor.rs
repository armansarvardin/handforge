//! `handforge doctor`: checks the installation and the workspace.
//!
//! A first version: git, the workspace and its configuration, the content,
//! the progress log and guard integrity. Each failed check prints `✗` and
//! makes the command exit 1; optional tools are reported for information.

use std::process::{Command, ExitCode};

use anyhow::Result;
use handforge_core::ports::ProgressStore;
use handforge_core::progress::Progress;

use crate::cli::Global;
use crate::content;
use crate::git::Git;
use crate::guard;
use crate::store::FileStore;
use crate::workspace;

struct Report {
    failed: bool,
}

impl Report {
    fn ok(&self, name: &str, detail: impl AsRef<str>) {
        println!("✓ {name:<10} {}", detail.as_ref());
    }

    fn fail(&mut self, name: &str, detail: impl AsRef<str>) {
        self.failed = true;
        println!("✗ {name:<10} {}", detail.as_ref());
    }

    fn info(&self, name: &str, detail: impl AsRef<str>) {
        println!("· {name:<10} {}", detail.as_ref());
    }
}

/// The first line of `<program> --version`, if it runs.
fn version(program: &str) -> Option<String> {
    let out = Command::new(program).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(str::to_owned)
}

pub fn run(g: &Global) -> Result<ExitCode> {
    let mut r = Report { failed: false };
    let cwd = std::env::current_dir()?;

    match Git::preflight(&cwd) {
        Ok(()) => r.ok(
            "git",
            version("git").unwrap_or_else(|| "installed".into()) + ", commit identity set",
        ),
        Err(e) => r.fail("git", e.0),
    }

    let root = match workspace::discover(g.workspace.as_deref(), &cwd) {
        Ok(root) => {
            r.ok("workspace", root.display().to_string());
            root
        }
        Err(e) => {
            r.fail("workspace", e.to_string());
            return finish(&r);
        }
    };
    let ws = match workspace::load(&root) {
        Ok(ws) => {
            r.ok(
                "config",
                format!(
                    "{} (track {}, guard {})",
                    workspace::CONFIG_FILE,
                    ws.config.track,
                    ws.config.guard.as_str()
                ),
            );
            ws
        }
        Err(e) => {
            r.fail("config", e.to_string());
            return finish(&r);
        }
    };

    match content::load(&ws.config, g.content.as_deref()) {
        Ok(c) => r.ok("content", format!("version {}", c.version)),
        Err(e) => r.fail("content", e.to_string()),
    }

    let store = FileStore::in_workspace(&root);
    let progress = match store.load() {
        Ok(log) if log.is_read_only() => {
            r.fail(
                "progress",
                "the progress log has events from a newer handforge; upgrade handforge",
            );
            Progress::from_events(&log.events)
        }
        Ok(log) => {
            r.ok(
                "progress",
                format!("{} ({} events)", ws.rel(store.path()), log.events.len()),
            );
            Progress::from_events(&log.events)
        }
        Err(e) => {
            r.fail("progress", e.0);
            Progress::from_events(&[])
        }
    };

    let report = guard::integrity(&ws, &progress);
    let line = report.status_line();
    let line = line.strip_prefix("guard: ").unwrap_or(&line).to_string();
    if report.ok {
        r.ok(
            "guard",
            format!(
                "{line} ({} location{})",
                report.locations.len(),
                if report.locations.len() == 1 { "" } else { "s" }
            ),
        );
    } else {
        r.fail("guard", line);
        for l in &report.locations {
            for f in l.problems() {
                println!("    {} {}", l.display(f), f.state.as_str());
            }
        }
        if let Some(w) = report.warning() {
            println!("    {w}");
        }
    }

    match version("typst") {
        Some(v) => r.info("typst", format!("{v} (renders PDF documents)")),
        None => r.info(
            "typst",
            "not found; only needed for `handforge author render`",
        ),
    }
    match version("gh") {
        Some(v) => r.info("gh", v),
        None => r.info(
            "gh",
            "not found; optional, for creating challenge repositories",
        ),
    }
    finish(&r)
}

fn finish(r: &Report) -> Result<ExitCode> {
    Ok(if r.failed {
        ExitCode::from(crate::exit::FAILED)
    } else {
        ExitCode::SUCCESS
    })
}
