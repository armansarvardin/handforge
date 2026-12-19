//! Spec: Isolation and cleanup — interrupted check run. A separate test
//! binary, because interrupting is process-wide.

#[path = "integration/common.rs"]
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use handforge_harness::{
    ChallengeTarget, CheckRequest, HarnessError, clear_interrupt, interrupt, live_process_groups,
    run_checks,
};

use common::{Content, manifest, pidfile_lines, port_free, wait_dead};

/// Ctrl-C while a proxy check waits on a slow fixture upstream: the proxy is
/// killed, the upstream stops, both ports are free and the case directory
/// is gone before `run_checks` returns.
#[test]
fn interrupt_during_a_server_check_cleans_up_everything() {
    let scratch = tempfile::tempdir().unwrap();
    let pidfile = scratch.path().join("pids");
    let c = Content::new();
    c.check(
        "m1",
        &format!(
            r#"
[server]
args = ["--port", "{{port}}", "--upstream", "{{upstream.slow}}", "--pidfile", {pidfile:?}]

[upstream.slow]
service = "slow_http"
delay_ms = 30000

[[case]]
id = "waits-on-the-upstream"
timeout_ms = 60000
steps = [
  {{ http = {{ path = "/", expect = {{ status = 200 }} }} }},
]
"#,
            pidfile = pidfile.display().to_string()
        ),
    );
    let target = ChallengeTarget::new(
        c.path(),
        manifest("toy", "toy-proxy", &[("m1", true)]),
        vec!["m1".into()],
    );
    let req = CheckRequest::new(c.path(), target, "rust");
    let run = std::thread::spawn(move || run_checks(&req, &mut std::io::sink()));

    // Wait for the proxy to start, then give the request time to reach the upstream.
    let deadline = Instant::now() + Duration::from_secs(20);
    while pidfile_lines(&pidfile).len() < 2 {
        assert!(Instant::now() < deadline, "the proxy never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    let lines = pidfile_lines(&pidfile);
    let server: Vec<&str> = lines[0].split_whitespace().collect();
    let (pid, port, cwd): (u32, u16, &str) = (
        server[0].parse().unwrap(),
        server[1].parse().unwrap(),
        server[2],
    );
    let upstream: std::net::SocketAddr =
        lines[1].strip_prefix("upstream ").unwrap().parse().unwrap();
    assert!(
        !port_free(port) && !port_free(upstream.port()),
        "both should be listening before the interrupt"
    );

    let interrupted_at = Instant::now();
    interrupt();
    let result = run.join().unwrap();
    let took = interrupted_at.elapsed();
    clear_interrupt();

    assert!(
        matches!(result, Err(HarnessError::Interrupted)),
        "{result:?}"
    );
    assert!(took < Duration::from_secs(3), "cleanup took {took:?}");
    assert!(wait_dead(pid), "the proxy {pid} survived the interrupt");
    assert!(port_free(port), "the proxy port {port} is still bound");
    assert!(
        port_free(upstream.port()),
        "the fixture upstream port {} is still bound",
        upstream.port()
    );
    assert!(
        !Path::new(cwd).exists(),
        "the case directory {cwd} was not removed"
    );
    assert!(
        live_process_groups().is_empty(),
        "{:?}",
        live_process_groups()
    );
}
