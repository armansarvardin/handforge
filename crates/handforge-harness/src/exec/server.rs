//! Server cases: start the learner's server on a free port, wait until it
//! accepts connections, run steps or a probe, then tear everything down.

use std::collections::{BTreeMap, HashMap};
use std::net::{SocketAddr, TcpStream};
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::cli::stderr_tail;
use super::steps::{StepAbort, StepCtx, run_steps};
use super::{CaseOutcome, RunEnv, copy_files};
use crate::dsl::{Case, ServerSpec, StepNode, UpstreamSpec};
use crate::error::HarnessError;
use crate::net::free_port;
use crate::probes::{ProbeCtx, ProbeSpec};
use crate::process::{Capture, CaseDir, Keep, Proc, describe_status, is_interrupted};
use crate::report::{Failure, FailureKind};
use crate::subst::Subst;
use crate::text::human_ms;
use crate::upstream::UpstreamSet;

/// How often readiness is polled.
const READY_POLL: Duration = Duration::from_millis(25);
/// Server output kept for failure reports.
const SERVER_OUTPUT_CAP: usize = 16 * 1024;

/// What to do once the server is up.
pub(crate) enum ServerBody<'a> {
    Steps(&'a [StepNode]),
    Probe(&'a ProbeSpec),
}

/// Runs a server case (also used by bench workloads).
pub(crate) fn run_server_body(
    case: &Case,
    server: &ServerSpec,
    body: ServerBody<'_>,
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
    let port = match free_port() {
        Ok(p) => p,
        Err(e) => return setup(format!("could not find a free port: {e}")),
    };
    subst.port = Some(port);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let mut cmd = env.program.command();
    cmd.args(server.args.iter().map(|a| subst.apply(a)))
        .current_dir(dir.path())
        .env("PORT", port.to_string())
        .envs(
            server
                .env
                .iter()
                .chain(&case.env)
                .map(|(k, v)| (k.clone(), subst.apply(v))),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut proc = match Proc::spawn(cmd) {
        Ok(p) => p,
        Err(_) if is_interrupted() => return Err(HarnessError::Interrupted),
        Err(e) => return setup(format!("could not start {}: {e}", env.program.display)),
    };
    let out = Capture::spawn(
        proc.take_stdout().expect("piped"),
        Keep::Tail,
        SERVER_OUTPUT_CAP,
    );
    let err = Capture::spawn(
        proc.take_stderr().expect("piped"),
        Keep::Tail,
        SERVER_OUTPUT_CAP,
    );

    let finish = |proc: &mut Proc, mut f: Failure| {
        proc.terminate();
        let stderr = err.finish(Duration::from_millis(500));
        if f.stderr.is_none() {
            f.stderr = stderr_tail(&stderr.bytes);
        }
        let stdout = out.finish(Duration::from_millis(100));
        if f.stderr.is_none() && !stdout.bytes.is_empty() {
            f.notes.push(format!(
                "server stdout: {}",
                crate::text::quoted(&stdout.bytes, 300)
            ));
        }
        f
    };

    // Readiness: poll TCP connects until the port accepts.
    let ready_timeout = server.ready_timeout();
    let ready_deadline = Instant::now() + ready_timeout;
    loop {
        if is_interrupted() {
            proc.terminate();
            return Err(HarnessError::Interrupted);
        }
        if let Some(status) = proc.try_status() {
            let f = Failure::new(
                FailureKind::ServerExited,
                format!(
                    "the server exited ({}) before it started listening on port {port}",
                    describe_status(&status)
                ),
            );
            return Ok(CaseOutcome::fail(finish(&mut proc, f)));
        }
        if TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok() {
            break;
        }
        if Instant::now() >= ready_deadline {
            let f = Failure::new(
                FailureKind::ServerNotListening,
                format!(
                    "the server did not start listening on port {port} within {}",
                    human_ms(ready_timeout.as_millis() as u64)
                ),
            )
            .with_note("the harness passes the port as {port} in the arguments and as the PORT environment variable; listen on 127.0.0.1 or 0.0.0.0");
            return Ok(CaseOutcome::fail(finish(&mut proc, f)));
        }
        std::thread::sleep(READY_POLL);
    }

    let deadline = Instant::now() + case.timeout();
    let (failure, metrics) = match body {
        ServerBody::Steps(steps) => {
            let cx = StepCtx {
                addr,
                deadline,
                timeout_ms: case.timeout_ms,
                subst: &subst,
                upstreams: &upstreams,
                fixtures: &env.fixtures,
            };
            let mut conns = HashMap::new();
            let r = run_steps(steps, &mut conns, &cx, "");
            drop(conns);
            match r {
                Ok(()) => (None, BTreeMap::new()),
                Err(StepAbort::Interrupted) => {
                    proc.terminate();
                    return Err(HarnessError::Interrupted);
                }
                Err(StepAbort::Fail(f)) => (Some(*f), BTreeMap::new()),
            }
        }
        ServerBody::Probe(probe) => {
            let pcx = ProbeCtx {
                addr,
                deadline,
                subst: &subst,
                upstreams: &upstreams,
            };
            let o = probe.run(&pcx);
            if is_interrupted() {
                proc.terminate();
                return Err(HarnessError::Interrupted);
            }
            (o.failure, o.metrics)
        }
    };
    let exited = proc.try_status();
    let failure = failure.map(|mut f| {
        if let Some(s) = exited {
            f.notes.push(format!(
                "the server exited ({}) during the case",
                describe_status(&s)
            ));
        }
        finish(&mut proc, f)
    });
    proc.terminate();
    drop(upstreams);
    drop(dir);
    Ok(CaseOutcome { failure, metrics })
}
