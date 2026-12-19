//! The CLI case executor: a fresh temporary directory, arguments, stdin and
//! input files in; exit code, stdout, stderr and output files compared.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::{CaseOutcome, RunEnv, copy_files};
use crate::build::feed_stdin;
use crate::dsl::{Case, CliCase, ExitExpect, Stdin, UpstreamSpec};
use crate::error::HarnessError;
use crate::matcher::MatchCtx;
use crate::process::{Capture, CaseDir, Keep, Proc, Waited, describe_status, is_interrupted};
use crate::report::{Failure, FailureKind, Mismatch};
use crate::subst::Subst;
use crate::text::{human_ms, quoted};
use crate::upstream::UpstreamSet;

/// stdout kept for matching.
const STDOUT_CAP: usize = 64 * 1024 * 1024;
/// stderr kept for matching.
const STDERR_CAP: usize = 4 * 1024 * 1024;
/// stderr shown in a failure report.
pub(crate) const STDERR_TAIL: usize = 2_000;

pub(crate) fn stderr_tail(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(STDERR_TAIL);
    let mut s: String = chars[start..].iter().collect();
    if start > 0 {
        s.insert_str(0, "… ");
    }
    Some(s.trim_end().to_string())
}

pub(super) fn run(
    case: &Case,
    cli: &CliCase,
    upstream_specs: &BTreeMap<String, UpstreamSpec>,
    env: &RunEnv<'_>,
) -> Result<CaseOutcome, HarnessError> {
    let setup = |m: String| Ok(CaseOutcome::fail(Failure::new(FailureKind::Setup, m)));
    let dir = CaseDir::new().map_err(|e| HarnessError::io("creating a case directory", e))?;
    if let Err(m) = copy_files(&case.files, &env.fixtures, dir.path()) {
        return setup(m);
    }
    let mut subst = Subst {
        fixtures: env.fixtures.clone(),
        tmp: Some(dir.path().to_path_buf()),
        ..Subst::default()
    };
    let upstreams = match UpstreamSet::start(upstream_specs, &subst) {
        Ok(u) => u,
        Err(e) => return setup(format!("could not start the fixture upstreams: {e}")),
    };
    subst.upstreams = upstreams.addrs();
    let stdin = match &cli.stdin {
        None => None,
        Some(Stdin::Text(t)) => Some(subst.apply(t).into_bytes()),
        Some(Stdin::Bytes(b)) => Some(b.clone()),
        Some(Stdin::File(p)) => match std::fs::read(env.fixtures.join(p)) {
            Ok(b) => Some(b),
            Err(e) => return setup(format!("could not read fixtures/{p}: {e}")),
        },
    };

    let mut cmd = env.program.command();
    cmd.args(cli.args.iter().map(|a| subst.apply(a)))
        .current_dir(dir.path())
        .envs(case.env.iter().map(|(k, v)| (k.clone(), subst.apply(v))))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut proc = match Proc::spawn(cmd) {
        Ok(p) => p,
        Err(_) if is_interrupted() => return Err(HarnessError::Interrupted),
        Err(e) => return setup(format!("could not start {}: {e}", env.program.display)),
    };
    if let Some(data) = stdin {
        feed_stdin(proc.take_stdin(), data);
    }
    let out = Capture::spawn(proc.take_stdout().expect("piped"), Keep::Head, STDOUT_CAP);
    let err = Capture::spawn(proc.take_stderr().expect("piped"), Keep::Head, STDERR_CAP);
    let waited = proc.wait_until(Instant::now() + case.timeout());
    proc.terminate();
    let stdout = out.finish(Duration::from_secs(1));
    let stderr = err.finish(Duration::from_secs(1));

    let status = match waited {
        Waited::Interrupted => return Err(HarnessError::Interrupted),
        Waited::TimedOut => {
            let mut f = Failure::new(
                FailureKind::Timeout,
                format!(
                    "the program did not finish within the {} time limit and was killed",
                    human_ms(case.timeout_ms)
                ),
            );
            if !stdout.bytes.is_empty() {
                f.notes.push(format!(
                    "stdout before the timeout: {}",
                    quoted(&stdout.bytes, 200)
                ));
            }
            f.stderr = stderr_tail(&stderr.bytes);
            return Ok(CaseOutcome::fail(f));
        }
        Waited::Exited(s) => s,
    };

    let mcx = MatchCtx {
        fixtures: &env.fixtures,
        subst: &subst,
    };
    let mut mismatches = Vec::new();
    let mut checked_stderr = false;
    if let Some(m) = &cli.expect.stdout
        && let Err(mut mm) = m.check("stdout", &stdout.bytes, &mcx)
    {
        if stdout.truncated() {
            mm.note = Some(format!(
                "stdout was cut at {} MiB",
                STDOUT_CAP / (1024 * 1024)
            ));
        }
        mismatches.push(*mm);
    }
    if let Some(m) = &cli.expect.stderr {
        checked_stderr = true;
        if let Err(mm) = m.check("stderr", &stderr.bytes, &mcx) {
            mismatches.push(*mm);
        }
    }
    for (name, m) in &cli.expect.files {
        let subject = format!("file {name}");
        match std::fs::read(dir.path().join(name)) {
            Ok(bytes) => {
                if let Err(mm) = m.check(&subject, &bytes, &mcx) {
                    mismatches.push(*mm);
                }
            }
            Err(e) => mismatches.push(Mismatch {
                note: Some(format!(
                    "the program did not leave {name} in its working directory ({e})"
                )),
                ..Mismatch::scalar(subject, "a file", "no file")
            }),
        }
    }
    let exit_ok = match (cli.expect.exit, status.code()) {
        (ExitExpect::Any, _) => true,
        (ExitExpect::Code(want), Some(got)) => want == got,
        (ExitExpect::Nonzero, Some(got)) => got != 0,
        (_, None) => false,
    };
    if !exit_ok {
        let want = match cli.expect.exit {
            ExitExpect::Code(c) => c.to_string(),
            ExitExpect::Nonzero => "a non-zero exit code".to_string(),
            ExitExpect::Any => unreachable!("any always matches"),
        };
        let got = match status.code() {
            Some(c) => c.to_string(),
            None => describe_status(&status),
        };
        mismatches.push(Mismatch::scalar("exit code", want, got));
    }
    if mismatches.is_empty() {
        return Ok(CaseOutcome::pass());
    }
    let mut f = Failure::from_mismatches(mismatches);
    if !checked_stderr {
        f.stderr = stderr_tail(&stderr.bytes);
    }
    if stdout.bytes.is_empty() && cli.expect.stdout.is_some() {
        f.notes.push("the program printed nothing on stdout".into());
    }
    Ok(CaseOutcome::fail(f))
}
