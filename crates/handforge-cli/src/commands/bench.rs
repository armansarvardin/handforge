//! `handforge bench [--workload <id>]… [--challenge <id>] [--json]`: run the
//! challenge's benchmark workloads, compare them with thresholds scaled by
//! `bench.scale`, append the results to `.handforge/bench/<challenge>.jsonl`,
//! and record a performance milestone once its thresholds are met and its
//! checks pass.

use std::io::Write;
use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_core::events::{EventKind, PassSource};
use handforge_harness::{BenchReport, BenchRequest, HarnessError, run_bench};
use serde_json::json;

use crate::cli::{BenchArgs, Global};
use crate::commands::check::{INTERRUPTED, execute, installed, request};
use crate::exit::{refused, usage};
use crate::session::Session;

pub fn run(g: &Global, a: BenchArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let started = s.started_challenge(a.challenge.as_deref())?;
    let ch = installed(&s.content, &started.id)?;
    if ch.manifest.bench.is_none() {
        return Err(refused(format!(
            "`{}` has no benchmarks; its milestones are checked with `handforge check`",
            started.id
        )));
    }
    let scale = s.ws.config.bench.scale;
    let mut req = BenchRequest::new(
        &started.dir,
        &ch.dir,
        ch.manifest.clone(),
        &started.language,
    );
    req.scale = scale;
    req.workloads = (!a.workload.is_empty()).then(|| a.workload.clone());
    let _ = handforge_harness::install_interrupt_handler();
    let report = match run_bench(&req, &mut std::io::stderr()) {
        Ok(r) => r,
        Err(HarnessError::Interrupted) => {
            eprintln!("interrupted: stopped every process and removed the temporary directories");
            return Ok(ExitCode::from(INTERRUPTED));
        }
        Err(e @ (HarnessError::UnknownWorkload { .. } | HarnessError::InvalidScale(_))) => {
            return Err(usage(e.to_string()));
        }
        Err(e @ HarnessError::Dsl(_)) => {
            return Err(refused(format!(
                "content error: {e}. This is a problem with the challenge, not your code; run `handforge update`, or report it with `handforge report`"
            )));
        }
        Err(e) => return Err(anyhow::Error::new(e)),
    };
    if a.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.text());
    }
    append_history(&s, &started.id, &report)?;

    // Performance milestones: thresholds met here, checks passing too.
    let progress = s.progress();
    let cp = progress
        .get(&started.id)
        .context("started challenge has progress")?;
    let mut recorded = Vec::new();
    for ms in ch.manifest.milestones.iter().filter(|m| m.performance) {
        match report.milestone_gate(&ms.id) {
            None => {}
            Some(false) => eprintln!(
                "`{}` is not passed: its performance thresholds are not met (bench.scale = {scale})",
                ms.id
            ),
            Some(true) if cp.local_passes.contains(&ms.id) => {}
            Some(true) => {
                let req = request(&s, ch, &started, vec![ms.id.clone()]);
                let Some(checks) = execute(&req)? else {
                    return Ok(ExitCode::from(INTERRUPTED));
                };
                if checks.passed() {
                    recorded.push(ms.id.clone());
                } else {
                    eprintln!(
                        "`{}` meets its thresholds, but its checks fail; run `handforge check --milestone {}`",
                        ms.id, ms.id
                    );
                }
            }
        }
    }
    let version = s.content.version.clone();
    s.append(
        recorded
            .iter()
            .map(|m| EventKind::MilestonePassed {
                challenge: started.id.clone(),
                milestone: m.clone(),
                content_version: version.clone(),
                source: PassSource::Local,
            })
            .collect(),
    )?;
    for m in &recorded {
        eprintln!("recorded: performance milestone `{m}` passes locally");
        if s.ws.config.git.auto_commit {
            match crate::git::auto_commit(&started.dir, &started.id, m) {
                Ok(true) => eprintln!(
                    "committed: {} (not pushed)",
                    crate::git::auto_commit_message(&started.id, m)
                ),
                Ok(false) => {}
                Err(e) => eprintln!("warning: auto-commit failed: {}", e.0),
            }
        }
    }
    Ok(if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(crate::exit::FAILED)
    })
}

/// Appends one line per run to `.handforge/bench/<challenge>.jsonl`.
fn append_history(s: &Session, id: &str, report: &BenchReport) -> Result<()> {
    let dir = s.ws.root.join(".handforge/bench");
    std::fs::create_dir_all(&dir)?;
    let line = json!({
        "ts": s.now,
        "challenge": id,
        "content_version": s.content.version,
        "scale": report.scale,
        "passed": report.passed(),
        "workloads": report.outcomes(),
    });
    let path = dir.join(format!("{id}.jsonl"));
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    writeln!(f, "{line}")?;
    Ok(())
}
