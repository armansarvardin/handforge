//! The build runner and the program under test.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use handforge_core::model::LanguageSpec;
use serde::Serialize;

use crate::error::HarnessError;
use crate::process::{Proc, Waited, describe_status, is_interrupted};
use crate::text::human_ms;

/// The most build output kept in [`BuildOutcome::output`].
pub const BUILD_OUTPUT_CAP: usize = 256 * 1024;

/// How a build ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildStatus {
    Ok,
    /// The command exited non-zero (or the program it should produce is missing).
    Failed,
    /// The build took longer than the limit and was stopped.
    TimedOut,
    /// The command could not be started.
    Error,
}

/// The result of running a challenge's build command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildOutcome {
    pub command: String,
    pub status: BuildStatus,
    /// A one-line explanation (`exit code 101`, `stopped after the 600 s build limit`, …).
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    /// stdout and stderr, interleaved, capped at [`BUILD_OUTPUT_CAP`] bytes.
    pub output: String,
    pub output_truncated: bool,
}

impl BuildOutcome {
    pub fn ok(&self) -> bool {
        self.status == BuildStatus::Ok
    }
}

/// Runs `command` with `sh -c` in `dir`, in its own process group.
///
/// Output (stdout and stderr) is streamed to `out` as it arrives and a copy
/// capped at [`BUILD_OUTPUT_CAP`] is kept in the outcome. `CARGO_TARGET_DIR`
/// is removed from the environment so that run paths such as
/// `target/release/{bin}` are relative to `dir`. After `timeout` the build is
/// stopped (`SIGTERM`, then `SIGKILL`) and reported as timed out.
///
/// Returns `Err` only for an interruption.
pub fn run_build(
    command: &str,
    dir: &Path,
    timeout: Duration,
    out: &mut dyn Write,
) -> Result<BuildOutcome, HarnessError> {
    let started = Instant::now();
    let mut outcome = BuildOutcome {
        command: command.to_string(),
        status: BuildStatus::Ok,
        message: String::new(),
        exit_code: None,
        duration_ms: 0,
        output: String::new(),
        output_truncated: false,
    };
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(command)
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut proc = match Proc::spawn(cmd) {
        Ok(p) => p,
        Err(e) if is_interrupted() => {
            let _ = e;
            return Err(HarnessError::Interrupted);
        }
        Err(e) => {
            outcome.status = BuildStatus::Error;
            outcome.message = format!(
                "could not start `sh -c {command}` in {}: {e}",
                dir.display()
            );
            return Ok(outcome);
        }
    };

    enum Msg {
        Data(Vec<u8>),
        Eof,
    }
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut streams = 0;
    let spawn_reader = |mut r: Box<dyn Read + Send>, tx: mpsc::Sender<Msg>| {
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 8192];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(Msg::Data(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = tx.send(Msg::Eof);
        });
    };
    if let Some(o) = proc.take_stdout() {
        spawn_reader(Box::new(o), tx.clone());
        streams += 1;
    }
    if let Some(e) = proc.take_stderr() {
        spawn_reader(Box::new(e), tx.clone());
        streams += 1;
    }
    drop(tx);

    let deadline = started + timeout;
    let mut kept: Vec<u8> = Vec::new();
    let mut total = 0usize;
    let mut eofs = 0;
    let mut exited_at: Option<Instant> = None;
    let mut timed_out = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Msg::Data(d)) => {
                let _ = out.write_all(&d);
                total += d.len();
                let room = BUILD_OUTPUT_CAP.saturating_sub(kept.len());
                kept.extend_from_slice(&d[..d.len().min(room)]);
            }
            Ok(Msg::Eof) => eofs += 1,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => eofs = streams,
        }
        if is_interrupted() {
            proc.terminate();
            return Err(HarnessError::Interrupted);
        }
        if exited_at.is_none() && proc.try_status().is_some() {
            exited_at = Some(Instant::now());
        }
        if eofs >= streams && exited_at.is_some() {
            break;
        }
        // A background process kept the pipes open after the build exited.
        if exited_at.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            break;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
    }
    let _ = out.flush();
    let status = if timed_out {
        proc.terminate();
        None
    } else {
        let s = match proc.wait_until(Instant::now() + Duration::from_secs(5)) {
            Waited::Exited(s) => Some(s),
            Waited::Interrupted => {
                proc.terminate();
                return Err(HarnessError::Interrupted);
            }
            Waited::TimedOut => None,
        };
        proc.terminate();
        s
    };
    while let Ok(Msg::Data(d)) = rx.try_recv() {
        let _ = out.write_all(&d);
        total += d.len();
        let room = BUILD_OUTPUT_CAP.saturating_sub(kept.len());
        kept.extend_from_slice(&d[..d.len().min(room)]);
    }
    outcome.duration_ms = started.elapsed().as_millis() as u64;
    outcome.output_truncated = total > kept.len();
    outcome.output = String::from_utf8_lossy(&kept).into_owned();
    match status {
        _ if timed_out => {
            outcome.status = BuildStatus::TimedOut;
            outcome.message = format!(
                "the build took longer than the {} limit and was stopped",
                human_ms(timeout.as_millis() as u64)
            );
        }
        Some(s) if s.success() => {
            outcome.message = "ok".to_string();
            outcome.exit_code = Some(0);
        }
        Some(s) => {
            outcome.status = BuildStatus::Failed;
            outcome.exit_code = s.code();
            outcome.message = format!("the build command failed ({})", describe_status(&s));
        }
        None => {
            outcome.status = BuildStatus::Failed;
            outcome.message = "the build command did not exit".to_string();
        }
    }
    Ok(outcome)
}

/// The program under test: how to start it, resolved against the source directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// The executable (absolute when the run command names a relative path).
    pub program: PathBuf,
    /// Arguments from the run command (before any case arguments).
    pub args: Vec<String>,
    /// The run command with `{bin}` substituted, as shown in reports.
    pub display: String,
}

impl Program {
    /// Resolves a language's `run` command.
    ///
    /// `{bin}` becomes `spec.bin` or the challenge id, and `{src}` the
    /// absolute source directory. The first word, when it contains a `/` and
    /// is relative, is resolved against `source_dir`; later words that
    /// contain a `/` and name an existing path under `source_dir` are too
    /// (so `node dist/main.js` works from a case's temporary directory).
    pub fn resolve(
        spec: &LanguageSpec,
        challenge_id: &str,
        source_dir: &Path,
    ) -> Result<Program, String> {
        let bin = spec.bin.as_deref().unwrap_or(challenge_id);
        let src = std::path::absolute(source_dir).unwrap_or_else(|_| source_dir.to_path_buf());
        let display = spec.run.replace("{bin}", bin).replace("{src}", ".");
        let full = spec
            .run
            .replace("{bin}", bin)
            .replace("{src}", &src.display().to_string());
        let words = shell_words::split(&full)
            .map_err(|e| format!("cannot parse the run command {:?}: {e}", spec.run))?;
        let Some((first, rest)) = words.split_first() else {
            return Err("the run command is empty".to_string());
        };
        let resolve = |w: &str| -> PathBuf {
            let p = Path::new(w);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                src.join(p)
            }
        };
        let program = if first.contains('/') {
            resolve(first)
        } else {
            PathBuf::from(first)
        };
        let args = rest
            .iter()
            .map(|w| {
                if w.contains('/') && !Path::new(w).is_absolute() && src.join(w).exists() {
                    src.join(w).display().to_string()
                } else {
                    w.clone()
                }
            })
            .collect();
        Ok(Program {
            program,
            args,
            display,
        })
    }

    /// For a program given by path: whether it exists.
    pub(crate) fn missing(&self) -> bool {
        self.program.components().count() > 1 && !self.program.exists()
    }

    pub(crate) fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args);
        c
    }
}

/// Writes `data` to a child's stdin on a background thread (so a program that
/// never reads stdin cannot deadlock the harness), then closes it.
pub(crate) fn feed_stdin(stdin: Option<std::process::ChildStdin>, data: Vec<u8>) {
    if let Some(mut s) = stdin {
        std::thread::spawn(move || {
            let _ = s.write_all(&data);
            let _ = s.flush();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(run: &str, bin: Option<&str>) -> LanguageSpec {
        LanguageSpec {
            build: "true".into(),
            run: run.into(),
            bin: bin.map(Into::into),
            deps: None,
        }
    }

    #[test]
    fn resolve_run_commands() {
        let dir = tempfile::tempdir().unwrap();
        let src = std::fs::canonicalize(dir.path()).unwrap();
        let p = Program::resolve(&spec("target/release/{bin}", None), "jq-lite", &src).unwrap();
        assert_eq!(p.program, src.join("target/release/jq-lite"));
        assert_eq!(p.display, "target/release/jq-lite");
        assert!(p.missing());
        let p =
            Program::resolve(&spec("target/release/{bin}", Some("jql")), "jq-lite", &src).unwrap();
        assert!(p.program.ends_with("jql"));

        std::fs::create_dir_all(src.join("dist")).unwrap();
        std::fs::write(src.join("dist/main.js"), "").unwrap();
        let p = Program::resolve(&spec("node dist/main.js --flag a/b", None), "x", &src).unwrap();
        assert_eq!(p.program, PathBuf::from("node"));
        assert_eq!(
            p.args,
            vec![
                src.join("dist/main.js").display().to_string(),
                "--flag".into(),
                "a/b".into()
            ]
        );
        assert!(!p.missing());
        assert!(Program::resolve(&spec("", None), "x", &src).is_err());
    }

    #[test]
    fn build_streams_output_and_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let o = run_build(
            "echo compiling; echo 'error: nope' >&2; exit 3",
            dir.path(),
            Duration::from_secs(10),
            &mut out,
        )
        .unwrap();
        assert_eq!(o.status, BuildStatus::Failed);
        assert_eq!(o.exit_code, Some(3));
        let streamed = String::from_utf8(out).unwrap();
        assert!(streamed.contains("compiling") && streamed.contains("error: nope"));
        assert!(o.output.contains("error: nope"));
        assert!(o.message.contains("exit code 3"));
    }

    #[test]
    fn build_timeout_stops_the_build() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let o = run_build(
            "sleep 30",
            dir.path(),
            Duration::from_millis(200),
            &mut std::io::sink(),
        )
        .unwrap();
        assert_eq!(o.status, BuildStatus::TimedOut);
        assert!(o.message.contains("200 ms limit"), "{}", o.message);
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn build_ok_and_target_dir_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let o = run_build(
            "echo \"[${CARGO_TARGET_DIR:-unset}]\"",
            dir.path(),
            Duration::from_secs(10),
            &mut out,
        )
        .unwrap();
        assert!(o.ok());
        assert_eq!(String::from_utf8(out).unwrap(), "[unset]\n");
    }
}
