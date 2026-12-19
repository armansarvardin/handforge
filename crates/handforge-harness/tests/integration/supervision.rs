//! Process supervision after timeouts (task 7.5). The interrupt half is in
//! `tests/interrupt.rs`.

use handforge_harness::{FailureKind, live_process_groups};

use crate::common::{Content, case, cases_in, pidfile_lines, port_free, wait_dead};

/// A CLI that spawns a child and hangs: after the timeout both are gone.
#[test]
fn cli_timeout_kills_the_whole_process_group() {
    let scratch = tempfile::tempdir().unwrap();
    let pidfile = scratch.path().join("pids");
    let c = Content::new();
    c.check(
        "m1",
        &format!(
            r#"
[[case]]
id = "hangs"
args = ["spawn-and-hang", {pidfile:?}]
timeout_ms = 500
"#,
            pidfile = pidfile.display().to_string()
        ),
    );
    let cs = cases_in(&c, "toy-cli");
    assert_eq!(
        case(&cs, "hangs").failure.as_ref().unwrap().kind,
        FailureKind::Timeout
    );
    let line = pidfile_lines(&pidfile).join(" ");
    let pids: Vec<u32> = line
        .split_whitespace()
        .map(|p| p.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 2, "{line}");
    for pid in pids {
        assert!(wait_dead(pid), "process {pid} survived the case");
    }
}

/// A server (with a child of its own) that never answers: after the case
/// times out, the server, its child and its port are gone, and so is the
/// case directory.
#[test]
fn server_timeout_kills_server_and_children_and_frees_the_port() {
    let scratch = tempfile::tempdir().unwrap();
    let pidfile = scratch.path().join("pids");
    let c = Content::new();
    c.check(
        "m1",
        &format!(
            r#"
[server]
args = ["--port", "{{port}}", "--spawn-child", "--pidfile", {pidfile:?}]

[[case]]
id = "hangs"
timeout_ms = 300
steps = [
  {{ connect = "c" }},
  {{ send = {{ conn = "c", data = "hello\n" }} }},
  {{ expect_line = {{ conn = "c", exact = "hi" }} }},
]
"#,
            pidfile = pidfile.display().to_string()
        ),
    );
    let cs = cases_in(&c, "toy-hang");
    assert_eq!(
        case(&cs, "hangs").failure.as_ref().unwrap().kind,
        FailureKind::Timeout
    );
    let lines = pidfile_lines(&pidfile);
    let server: Vec<&str> = lines
        .iter()
        .find(|l| !l.starts_with("child"))
        .unwrap()
        .split_whitespace()
        .collect();
    let (pid, port, cwd): (u32, u16, &str) = (
        server[0].parse().unwrap(),
        server[1].parse().unwrap(),
        server[2],
    );
    let child: u32 = lines
        .iter()
        .find_map(|l| l.strip_prefix("child "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(wait_dead(pid), "server {pid} survived");
    assert!(wait_dead(child), "server child {child} survived");
    assert!(port_free(port), "port {port} is still bound");
    assert!(
        !std::path::Path::new(cwd).exists(),
        "case directory {cwd} was not removed"
    );
    assert!(!live_process_groups().contains(&pid));
}
