//! Case executors: CLI cases, and server cases with steps or a probe.

mod cli;
mod server;
mod steps;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::build::Program;
use crate::dsl::{Case, CaseKind, FileCopy, Stdin, UpstreamSpec, step_lines};
use crate::error::HarnessError;
use crate::process::is_interrupted;
use crate::report::{CaseInput, CaseResult, CaseStatus, Failure};
use crate::text::{hex, quoted};

pub(crate) use server::{ServerBody, run_server_body};

/// What a case runs against.
pub(crate) struct RunEnv<'a> {
    pub program: &'a Program,
    /// Absolute path of the challenge's `fixtures/` directory.
    pub fixtures: PathBuf,
}

/// A case's failure (if any) and probe metrics.
#[derive(Debug, Default)]
pub(crate) struct CaseOutcome {
    pub failure: Option<Failure>,
    pub metrics: BTreeMap<String, f64>,
}

impl CaseOutcome {
    pub(crate) fn pass() -> Self {
        CaseOutcome::default()
    }

    pub(crate) fn fail(f: Failure) -> Self {
        CaseOutcome {
            failure: Some(f),
            metrics: BTreeMap::new(),
        }
    }
}

/// Runs one case. `Err` only when interrupted (or the harness itself cannot
/// create a temporary directory).
pub(crate) fn run_case(
    case: &Case,
    upstreams: &BTreeMap<String, UpstreamSpec>,
    env: &RunEnv<'_>,
) -> Result<CaseResult, HarnessError> {
    if is_interrupted() {
        return Err(HarnessError::Interrupted);
    }
    let started = Instant::now();
    let outcome = match &case.kind {
        CaseKind::Cli(cli) => cli::run(case, cli, upstreams, env)?,
        CaseKind::Steps { server, steps } => {
            run_server_body(case, server, ServerBody::Steps(steps), upstreams, env)?
        }
        CaseKind::Probe { server, probe, .. } => {
            run_server_body(case, server, ServerBody::Probe(probe), upstreams, env)?
        }
    };
    // The processes and the case directory are gone by now. A result
    // produced while being interrupted (a killed server, a cut connection)
    // says nothing about the program.
    if is_interrupted() {
        return Err(HarnessError::Interrupted);
    }
    let duration_ms = started.elapsed().as_millis() as u64;
    let failed = outcome.failure.is_some();
    Ok(CaseResult {
        id: case.id.clone(),
        status: if failed {
            CaseStatus::Fail
        } else {
            CaseStatus::Pass
        },
        duration_ms,
        explains: case.explains.clone(),
        guide: case.guide.clone(),
        input: failed.then(|| case_input(case, env.program)),
        failure: outcome.failure,
        metrics: outcome.metrics,
    })
}

/// Copies fixture files (or directories) into the case directory.
pub(crate) fn copy_files(files: &[FileCopy], fixtures: &Path, dir: &Path) -> Result<(), String> {
    for f in files {
        let from = fixtures.join(&f.from);
        let to = dir.join(&f.to);
        copy_path(&from, &to).map_err(|e| {
            format!(
                "could not copy fixtures/{} into the case directory: {e}",
                f.from
            )
        })?;
    }
    Ok(())
}

fn copy_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_path(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// The case's input as written (placeholders unsubstituted).
fn case_input(case: &Case, program: &Program) -> CaseInput {
    let join = |args: &[String]| {
        let mut parts = vec![program.display.clone()];
        if !args.is_empty() {
            parts.push(shell_words::join(args));
        }
        parts.join(" ")
    };
    let mut input = CaseInput {
        files: case
            .files
            .iter()
            .map(|f| {
                if f.from == f.to {
                    f.from.clone()
                } else {
                    format!("{} -> {}", f.from, f.to)
                }
            })
            .collect(),
        env: case.env.clone(),
        ..CaseInput::default()
    };
    match &case.kind {
        CaseKind::Cli(cli) => {
            input.command = join(&cli.args);
            input.stdin = cli.stdin.as_ref().map(|s| match s {
                Stdin::Text(t) => quoted(t.as_bytes(), 300),
                Stdin::Bytes(b) => format!("hex {}", hex(b, 64)),
                Stdin::File(p) => format!("fixtures/{p}"),
            });
        }
        CaseKind::Steps { server, steps } => {
            input.mode = Some("server".into());
            input.command = join(&server.args);
            input.env.extend(server.env.clone());
            step_lines(steps, "", &mut input.steps);
        }
        CaseKind::Probe {
            server, display, ..
        } => {
            input.mode = Some("server".into());
            input.command = join(&server.args);
            input.env.extend(server.env.clone());
            input.probe = Some(display.clone());
        }
    }
    input
}
