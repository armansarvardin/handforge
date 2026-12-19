//! Probes against toy servers (task 7.6).

use handforge_harness::FailureKind;

use crate::common::{Content, assert_pass, case, cases, cases_in};

#[test]
fn http_concurrent_get() {
    let c = Content::new();
    c.fixture("www/a.txt", b"A\n");
    c.check(
        "m1",
        r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]

[[case]]
id = "ok"
probe = { name = "http.concurrent_get", clients = 24, requests_each = 10, path = "/a.txt", body = "A\n" }

[[case]]
id = "keep-alive"
probe = { name = "http.concurrent_get", clients = 8, requests_each = 20, path = "/a.txt", keep_alive = true }

[[case]]
id = "missing"
probe = { name = "http.concurrent_get", clients = 4, requests_each = 2, path = "/missing" }
"#,
    );
    let cs = cases_in(&c, "toy-http");
    assert_pass(&cs, "ok");
    assert_eq!(case(&cs, "ok").metrics["requests"], 240.0);
    assert_pass(&cs, "keep-alive");
    let f = case(&cs, "missing").failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::Probe);
    assert!(
        f.message
            .contains("4 of 4 concurrent clients hit a failure"),
        "{}",
        f.message
    );
    assert!(
        f.message.contains("expected status 200, got 404 Not Found"),
        "{}",
        f.message
    );
}

#[test]
fn http_load_reports_throughput_and_percentiles() {
    let c = Content::new();
    c.fixture("www/a.txt", b"A\n");
    c.check(
        "m1",
        r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]

[[case]]
id = "load"
probe = { name = "http.load", clients = 4, duration_ms = 400, warmup_ms = 50, path = "/a.txt" }

[[case]]
id = "load-errors"
probe = { name = "http.load", clients = 2, duration_ms = 200, path = "/missing" }
"#,
    );
    let cs = cases_in(&c, "toy-http");
    assert_pass(&cs, "load");
    let m = &case(&cs, "load").metrics;
    assert!(m["requests"] > 0.0 && m["rps"] > 0.0, "{m:?}");
    assert!(
        m["p50_ms"] <= m["p95_ms"] && m["p95_ms"] <= m["p99_ms"] && m["p99_ms"] <= m["max_ms"],
        "{m:?}"
    );
    assert_eq!(m["errors"], 0.0);
    let f = case(&cs, "load-errors").failure.as_ref().unwrap();
    assert!(f.message.contains("no request succeeded"), "{}", f.message);
}

#[test]
fn tcp_concurrent_passes_on_a_threaded_server() {
    let cs = cases(
        "toy-echo",
        r#"
[server]
args = ["--port", "{port}"]

[[case]]
id = "many-clients"
probe = { name = "tcp.concurrent", clients = 32, repeat = 3, exchange = [
  { send = "hello {client}\n" },
  { expect_line = "hello {client}" },
  { send_hex = "2a0a" },
  { expect = "*\n" },
] }
"#,
    );
    assert_pass(&cs, "many-clients");
}

#[test]
fn tcp_concurrent_catches_a_sequential_server() {
    let cs = cases(
        "toy-echo",
        r#"
[server]
args = ["--port", "{port}", "--sequential"]

[[case]]
id = "sequential"
timeout_ms = 800
probe = { name = "tcp.concurrent", clients = 3, exchange = [{ send = "x\n" }, { expect_line = "x" }] }
"#,
    );
    let f = case(&cs, "sequential")
        .failure
        .as_ref()
        .unwrap_or_else(|| panic!("{:#?}", case(&cs, "sequential")));
    assert!(
        f.message.contains("of 3 concurrent clients failed"),
        "{}",
        f.message
    );
    assert!(
        f.notes
            .iter()
            .any(|n| n.contains("one connection at a time")),
        "{:?}",
        f.notes
    );
}

#[test]
fn memcached_text_script() {
    let cs = cases(
        "toy-kv",
        r#"
[server]
args = ["--port", "{port}"]

[[case]]
id = "script"
probe = { name = "memcached.text", ops = [
  { cmd = "set", key = "a", value = "1", flags = 5 },
  { cmd = "set", key = "multi", value = "line\r\nbreak" },
  { cmd = "get", key = "a", expect = { a = "1" }, flags = { a = 5 } },
  { cmd = "get", keys = ["a", "multi", "nope"], expect = { a = "1", multi = "line\r\nbreak" } },
  { cmd = "get", key = "a", conn = "other", expect = { a = "1" } },
  { cmd = "delete", key = "a" },
  { cmd = "delete", key = "a", expect = "NOT_FOUND" },
  { cmd = "get", key = "a" },
  { cmd = "raw", send = "bogus\r\n", expect = "ERROR" },
  { cmd = "sleep_ms", ms = 5 },
] }

[[case]]
id = "wrong-value"
probe = { name = "memcached.text", ops = [
  { cmd = "set", key = "k", value = "v1" },
  { cmd = "get", key = "k", expect = { k = "v2" } },
] }

[[case]]
id = "unsupported"
probe = { name = "memcached.text", ops = [{ cmd = "incr", key = "n", by = 1, expect = "NOT_FOUND" }] }
"#,
    );
    assert_pass(&cs, "script");
    let f = case(&cs, "wrong-value").failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::Mismatch);
    assert_eq!(
        f.message,
        "op 2 (get): key k: expected value \"v2\", got \"v1\""
    );
    assert_eq!(f.request.as_deref(), Some("get k\r\n"));
    let f = case(&cs, "unsupported").failure.as_ref().unwrap();
    assert!(
        f.message.contains("expected \"NOT_FOUND\", got \"ERROR\""),
        "{}",
        f.message
    );
}

#[test]
fn tcp_load_against_a_text_protocol() {
    let cs = cases(
        "toy-kv",
        r#"
[server]
args = ["--port", "{port}"]

[[case]]
id = "load"
probe = { name = "tcp.load", clients = 4, duration_ms = 300, setup = [
  { send = "set k{client} 0 0 1\r\nv\r\n" }, { expect = "STORED\r\n" },
], send = "get k{client}\r\n", expect = "VALUE k{client} 0 1\r\nv\r\nEND\r\n" }
"#,
    );
    assert_pass(&cs, "load");
    assert!(case(&cs, "load").metrics["requests"] > 0.0);
}

#[test]
fn ratelimit_burst_against_a_toy_proxy() {
    let cs = cases(
        "toy-proxy",
        r#"
[upstream.backend]
service = "echo_http"

[server]
args = ["--port", "{port}", "--upstream", "{upstream.backend}", "--limit", "5", "--window-ms", "60000"]

[[case]]
id = "burst"
probe = { name = "ratelimit.burst", requests = 12, allowed = 5, upstream = "backend", retry_after = true, window_ms = 5000 }

[[case]]
id = "burst-concurrent"
probe = { name = "ratelimit.burst", requests = 12, allowed = 5, tolerance = 1, concurrency = 4, upstream = "backend", window_ms = 5000 }

[[case]]
id = "refill"
server = { args = ["--port", "{port}", "--upstream", "{upstream.backend}", "--limit", "3", "--window-ms", "300"] }
probe = { name = "ratelimit.burst", requests = 6, allowed = 3, window_ms = 250, refill = { wait_ms = 400, requests = 3, allowed_min = 3 } }

[[case]]
id = "too-permissive"
probe = { name = "ratelimit.burst", requests = 10, allowed = 8, upstream = "backend", window_ms = 5000 }
"#,
    );
    assert_pass(&cs, "burst");
    assert_eq!(case(&cs, "burst").metrics["forwarded"], 5.0);
    assert_pass(&cs, "burst-concurrent");
    let refill = case(&cs, "refill");
    // The toy's window is 300 ms and the burst must fit in 250 ms; on a very
    // slow machine the probe says so instead of miscounting.
    if let Some(f) = &refill.failure {
        assert!(
            f.message.contains("longer than its 250 ms window"),
            "{}",
            f.message
        );
    }
    let f = case(&cs, "too-permissive").failure.as_ref().unwrap();
    assert_eq!(
        f.message,
        "expected 8 of 10 requests to be allowed, got 5 allowed and 5 rejected"
    );
}
