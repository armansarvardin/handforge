//! The TCP and HTTP executors (task 7.4).

use std::time::{Duration, Instant};

use handforge_harness::FailureKind;

use crate::common::{Content, assert_pass, case, cases, cases_in};

fn www() -> Content {
    let c = Content::new();
    c.fixture("www/a.txt", b"A\n").fixture("www/b.txt", b"B\n");
    c
}

/// The design document's server example, verbatim.
#[test]
fn keep_alive_two_requests() {
    let c = www();
    c.check(
        "m1",
        r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]
ready_timeout_ms = 5000

[[case]]
id = "keep-alive-two-requests"
explains = "HTTP/1.1 connections are persistent unless the client says otherwise."
steps = [
  { connect = "c1" },
  { send = { conn = "c1", data = "GET /a.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "A\n" } },
  { send = { conn = "c1", data = "GET /b.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "B\n" } },
]

[[case]]
id = "parallel-clients"
probe = { name = "http.concurrent_get", clients = 16, requests_each = 10, path = "/a.txt" }
"#,
    );
    let cs = cases_in(&c, "toy-http");
    assert_pass(&cs, "keep-alive-two-requests");
    assert_pass(&cs, "parallel-clients");
}

#[test]
fn http_steps_headers_head_close_and_port_env() {
    let c = www();
    c.check(
        "m1",
        r#"
[server]
# No --port: the toy falls back to the PORT environment variable.
args = ["--root", "{fixtures}/www"]

[[case]]
id = "http-step"
steps = [
  { http = { path = "/a.txt", expect = { status = 200, headers = { "content-type" = "text/plain", "Content-Length" = { regex = '^2$' } }, body = "A\n" } } },
  { http = { method = "HEAD", path = "/a.txt", expect = { status = 200, headers = { "content-length" = "2" } } } },
  { http = { conn = "k", path = "/a.txt", expect = { status = 200 } } },
  { http = { conn = "k", path = "/b.txt", expect = { body = { lines = "B" } } } },
  { http = { path = "/missing", expect = { status = 404 } } },
]

[[case]]
id = "server-closes"
steps = [
  { connect = "c" },
  { send = { conn = "c", data = "GET /a.txt HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n" } },
  { expect_http = { conn = "c", status = 200 } },
  { expect_closed = "c" },
]

[[case]]
id = "keeps-open"
steps = [
  { connect = "c" },
  { send = { conn = "c", data = "GET /a.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c", status = 200 } },
  { expect_closed = { conn = "c", within_ms = 200 } },
]
"#,
    );
    let cs = cases_in(&c, "toy-http");
    assert_pass(&cs, "http-step");
    assert_pass(&cs, "server-closes");
    let f = case(&cs, "keeps-open").failure.as_ref().unwrap();
    assert!(f.message.contains("stayed open"), "{}", f.message);
    assert_eq!(
        f.step.as_deref(),
        Some("step 4: expect_closed c within 200 ms")
    );
}

#[test]
fn tcp_steps_lines_bytes_hex_and_parallel() {
    let cs = cases(
        "toy-echo",
        r#"
[server]
args = ["--port", "{port}"]

[[case]]
id = "echo"
steps = [
  { connect = "a" },
  { connect = "b" },
  { send = { conn = "a", data = "ping {port}\r\n" } },
  { expect_line = { conn = "a", regex = '^ping \d+$' } },
  { send_hex = { conn = "b", data = "00 01 02" } },
  { expect_bytes = { conn = "b", hex = "000102" } },
  { parallel = [
      [ { send = { conn = "a", data = "one\n" } }, { expect_line = { conn = "a", exact = "one" } } ],
      [ { send = { conn = "b", data = "two\n" } }, { expect_bytes = { conn = "b", text = "two\n" } } ],
      [ { connect = "c" }, { send = { conn = "c", data = "{\"x\":1}\n" } }, { expect_line = { conn = "c", json = '{ "x": 1 }' } } ],
  ] },
  { send = { conn = "c", data = "still open\n" } },
  { expect_line = { conn = "c", exact = "still open" } },
  { close = "a" },
  { sleep_ms = 10 },
]

[[case]]
id = "wrong-bytes"
steps = [
  { connect = "a" },
  { send = { conn = "a", data = "abc" } },
  { expect_bytes = { conn = "a", text = "abd" } },
]
"#,
    );
    assert_pass(&cs, "echo");
    let f = case(&cs, "wrong-bytes").failure.as_ref().unwrap();
    assert_eq!(f.mismatches[0].expected, "61 62 64");
    assert_eq!(f.request.as_deref(), Some("abc"));
}

/// Spec: Network checks — server never starts listening.
#[test]
fn server_never_listens() {
    let started = Instant::now();
    let cs = cases(
        "toy-silent",
        r#"
[server]
args = ["--port", "{port}"]
ready_timeout_ms = 400

[[case]]
id = "never-listens"
steps = [{ connect = "c" }]
"#,
    );
    let f = case(&cs, "never-listens").failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::ServerNotListening);
    assert!(
        f.message
            .starts_with("the server did not start listening on port "),
        "{}",
        f.message
    );
    assert!(f.message.ends_with("within 400 ms"), "{}", f.message);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn server_exiting_before_listening_shows_stderr() {
    let cs = cases(
        "toy-silent",
        r#"
[server]
args = ["--exit-now"]

[[case]]
id = "exits"
steps = [{ connect = "c" }]
"#,
    );
    let f = case(&cs, "exits").failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::ServerExited);
    assert!(f.message.contains("exit code 3"), "{}", f.message);
    assert!(f.stderr.as_ref().unwrap().contains("giving up"));
}

#[test]
fn hanging_server_fails_with_a_timeout() {
    let cs = cases(
        "toy-hang",
        r#"
[server]
args = ["--port", "{port}"]

[[case]]
id = "no-answer"
timeout_ms = 300
steps = [
  { connect = "c" },
  { send = { conn = "c", data = "GET / HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c", status = 200 } },
]
"#,
    );
    let f = case(&cs, "no-answer").failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::Timeout);
    assert!(
        f.message
            .contains("timed out waiting for an HTTP response on c"),
        "{}",
        f.message
    );
    assert!(f.notes.iter().any(|n| n.contains("300 ms")));
    assert!(f.request.as_ref().unwrap().starts_with("GET / HTTP/1.1"));
}

/// Spec: Network checks — proxy with a fixture upstream.
#[test]
fn proxy_with_fixture_upstreams() {
    let c = www();
    c.check(
        "m1",
        r#"
[server]
args = ["--port", "{port}", "--upstream", "{upstream.backend}", "--limit", "100"]

[upstream.backend]
service = "echo_http"

[upstream.files]
service = "static_files"
root = "{fixtures}/www"

[upstream.slow]
service = "slow_http"
delay_ms = 200

[[case]]
id = "forwards-to-echo"
explains = "Allowed requests reach the upstream and its response comes back."
steps = [
  { expect_upstream = { upstream = "backend", requests = 0 } },
  { http = { path = "/hello?x=1", headers = { "X-Api-Key" = "k1" }, expect = { status = 200, body = "GET /hello?x=1\n", headers = { "x-upstream" = "backend", "x-echo-x-api-key" = "k1" } } } },
  { http = { path = "/status/503", expect = { status = 503 } } },
  { expect_upstream = { upstream = "backend", requests = 2 } },
]

[[case]]
id = "static-upstream"
server = { args = ["--port", "{port}", "--upstream", "{upstream.files}"] }
steps = [
  { http = { path = "/b.txt", expect = { status = 200, body = "B\n", headers = { "x-upstream" = "files" } } } },
  { http = { path = "/nope.txt", expect = { status = 404 } } },
]

[[case]]
id = "slow-upstream"
server = { args = ["--port", "{port}", "--upstream", "{upstream.slow}"] }
steps = [
  { http = { path = "/", expect = { status = 200, headers = { "x-upstream" = "slow" } } } },
]
"#,
    );
    let cs = cases_in(&c, "toy-proxy");
    assert_pass(&cs, "forwards-to-echo");
    assert_pass(&cs, "static-upstream");
    assert_pass(&cs, "slow-upstream");
    assert!(case(&cs, "slow-upstream").duration_ms >= 200);
}

#[test]
fn wrong_upstream_count_is_reported() {
    let cs = cases(
        "toy-proxy",
        r#"
[server]
args = ["--port", "{port}", "--upstream", "{upstream.backend}", "--limit", "1"]

[upstream.backend]
service = "echo_http"

[[case]]
id = "counts"
steps = [
  { http = { path = "/", expect = { status = 200 } } },
  { http = { path = "/", expect = { status = 429 } } },
  { expect_upstream = { upstream = "backend", requests = 2 } },
]
"#,
    );
    let f = case(&cs, "counts").failure.as_ref().unwrap();
    assert_eq!(
        f.message,
        "requests received by upstream backend: expected 2, got 1"
    );
}
