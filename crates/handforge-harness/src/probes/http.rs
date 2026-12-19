//! `http.concurrent_get` and `http.load`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{ProbeCtx, ProbeOutcome, check_range, load_duration, load_metrics, new_histogram};
use crate::net::{Conn, NetError, Response, build_request, header, read_response};
use crate::process::is_interrupted;
use crate::report::{Failure, FailureKind};
use crate::text::quoted;

fn eight() -> u32 {
    8
}
fn ten() -> u32 {
    10
}
fn thirty_two() -> u32 {
    32
}
fn root() -> String {
    "/".into()
}
fn get() -> String {
    "GET".into()
}
fn ok() -> u16 {
    200
}
fn yes() -> bool {
    true
}

/// `http.concurrent_get`: `clients` concurrent clients each send
/// `requests_each` requests for `path`; every response must have `status`
/// (and `body`, when given).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConcurrentGet {
    #[serde(default = "eight")]
    pub clients: u32,
    #[serde(default = "ten")]
    pub requests_each: u32,
    /// `{client}` is replaced by the client index.
    #[serde(default = "root")]
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// One persistent connection per client instead of one per request.
    #[serde(default)]
    pub keep_alive: bool,
    #[serde(default = "ok")]
    pub status: u16,
    /// The exact expected body.
    #[serde(default)]
    pub body: Option<String>,
}

/// Sends one request on `conn` (connecting if needed) and reads the response.
fn exchange(
    conn: &mut Option<Conn>,
    ctx: &ProbeCtx<'_>,
    request: &[u8],
    no_body: bool,
    deadline: Instant,
) -> Result<Response, NetError> {
    if conn.is_none() {
        *conn = Some(Conn::connect(ctx.addr, deadline).map_err(NetError::Io)?);
    }
    let c = conn.as_mut().expect("connected above");
    if let Err(e) = c.send(request, deadline) {
        *conn = None;
        return Err(NetError::Io(e));
    }
    let r = read_response(&mut c.source(deadline), no_body);
    if r.is_err() {
        *conn = None;
    }
    r
}

fn closes(r: &Response) -> bool {
    header(&r.headers, "connection").is_some_and(|v| v.eq_ignore_ascii_case("close"))
        || r.version == "HTTP/1.0"
}

impl ConcurrentGet {
    pub(crate) fn validate(&self) -> Result<(), String> {
        check_range("clients", self.clients.into(), 1, 1024)?;
        check_range("requests_each", self.requests_each.into(), 1, 100_000)?;
        check_range("status", self.status.into(), 100, 999)
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let ok = AtomicU64::new(0);
        let failures = Mutex::new(Vec::<String>::new());
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), ctx.subst.apply(v)))
            .collect();
        std::thread::scope(|s| {
            for c in 0..self.clients {
                let (ok, failures, headers) = (&ok, &failures, &headers);
                s.spawn(move || {
                    let path = ctx
                        .subst
                        .with_extra("client", c.to_string())
                        .apply(&self.path);
                    let req =
                        build_request("GET", &path, &ctx.host(), headers, b"", !self.keep_alive);
                    let mut conn = None;
                    for i in 0..self.requests_each {
                        if is_interrupted() {
                            return;
                        }
                        let problem = match exchange(&mut conn, ctx, &req, false, ctx.deadline) {
                            Ok(r) if r.status != self.status => Some(format!(
                                "expected status {}, got {}",
                                self.status,
                                r.status_line()
                            )),
                            Ok(r) if self.body.as_ref().is_some_and(|b| b.as_bytes() != r.body) => {
                                Some(format!(
                                    "expected body {}, got {}",
                                    quoted(self.body.as_deref().unwrap_or("").as_bytes(), 80),
                                    quoted(&r.body, 80)
                                ))
                            }
                            Ok(r) => {
                                ok.fetch_add(1, Ordering::Relaxed);
                                if !self.keep_alive || closes(&r) {
                                    conn = None;
                                }
                                None
                            }
                            Err(e) => Some(e.describe("the response")),
                        };
                        if let Some(p) = problem {
                            failures
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(format!("client {c}, request {}: {p} (GET {path})", i + 1));
                            return;
                        }
                    }
                });
            }
        });
        let ok = ok.load(Ordering::Relaxed);
        let total = u64::from(self.clients) * u64::from(self.requests_each);
        let metrics = BTreeMap::from([
            ("requests".to_string(), ok as f64),
            ("clients".to_string(), f64::from(self.clients)),
        ]);
        let failures = failures.into_inner().unwrap_or_else(|e| e.into_inner());
        if failures.is_empty() && ok == total {
            return ProbeOutcome::pass(metrics);
        }
        let mut f = Failure::new(
            FailureKind::Probe,
            match failures.first() {
                Some(first) => format!(
                    "{} of {} concurrent clients hit a failure ({ok} of {total} requests succeeded); first: {first}",
                    failures.len(),
                    self.clients
                ),
                None => format!("only {ok} of {total} requests completed"),
            },
        );
        for more in failures.iter().skip(1).take(4) {
            f.notes.push(more.clone());
        }
        ProbeOutcome::fail(f, metrics)
    }
}

/// `http.load`: `clients` connections send requests back to back for the
/// duration; reports throughput and latency percentiles.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Load {
    #[serde(default = "thirty_two")]
    pub clients: u32,
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// Requests in the first `warmup_ms` are not measured.
    #[serde(default)]
    pub warmup_ms: u64,
    #[serde(default = "root")]
    pub path: String,
    #[serde(default = "get")]
    pub method: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default = "yes")]
    pub keep_alive: bool,
    /// The status every response must have; others count as errors.
    #[serde(default = "ok")]
    pub status: u16,
    /// Errors tolerated before the probe fails.
    #[serde(default)]
    pub max_errors: u64,
}

impl Load {
    pub(crate) fn validate(&self) -> Result<(), String> {
        check_range("clients", self.clients.into(), 1, 4096)?;
        check_range("status", self.status.into(), 100, 999)?;
        load_duration(self.duration_s, self.duration_ms)?;
        if self.method.is_empty() || !self.method.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(format!(
                "method {:?} must be an uppercase token",
                self.method
            ));
        }
        Ok(())
    }

    pub(crate) fn total_duration(&self) -> Duration {
        load_duration(self.duration_s, self.duration_ms).unwrap_or_default()
            + Duration::from_millis(self.warmup_ms)
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let duration =
            load_duration(self.duration_s, self.duration_ms).unwrap_or(Duration::from_secs(10));
        let start = Instant::now();
        let measure_from = start + Duration::from_millis(self.warmup_ms);
        let end = measure_from + duration;
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), ctx.subst.apply(v)))
            .collect();
        let body = self
            .body
            .as_deref()
            .map(|b| ctx.subst.apply(b))
            .unwrap_or_default();
        let path = ctx.subst.apply(&self.path);
        let request = build_request(
            &self.method,
            &path,
            &ctx.host(),
            &headers,
            body.as_bytes(),
            !self.keep_alive,
        );
        let no_body = self.method == "HEAD";
        let read_deadline = (end + Duration::from_secs(5)).min(ctx.deadline);

        let results: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..self.clients)
                .map(|_| {
                    let request = &request;
                    s.spawn(move || {
                        let mut h = new_histogram();
                        let (mut ok, mut errors) = (0u64, 0u64);
                        let mut first_error: Option<String> = None;
                        let mut conn: Option<Conn> = None;
                        while Instant::now() < end && !is_interrupted() {
                            let t0 = Instant::now();
                            let measured = t0 >= measure_from;
                            let result = exchange(&mut conn, ctx, request, no_body, read_deadline);
                            let problem = match result {
                                Ok(r) if r.status == self.status => {
                                    if measured {
                                        let us = t0.elapsed().as_micros().max(1) as u64;
                                        let _ = h.record(us.min(60_000_000));
                                        ok += 1;
                                    }
                                    if !self.keep_alive || closes(&r) {
                                        conn = None;
                                    }
                                    None
                                }
                                Ok(r) => Some(format!(
                                    "expected status {}, got {}",
                                    self.status,
                                    r.status_line()
                                )),
                                Err(e) => Some(e.describe("the response")),
                            };
                            if let Some(p) = problem {
                                if measured {
                                    errors += 1;
                                }
                                first_error.get_or_insert(p);
                                conn = None;
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        }
                        (h, ok, errors, first_error)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let measured = Instant::now()
            .min(end)
            .saturating_duration_since(measure_from);
        let mut hist = new_histogram();
        let (mut ok, mut errors, mut first) = (0, 0, None);
        for (h, o, e, f) in results {
            let _ = hist.add(&h);
            ok += o;
            errors += e;
            if first.is_none() {
                first = f;
            }
        }
        let metrics = load_metrics(&hist, ok, errors, measured);
        if is_interrupted() {
            return ProbeOutcome::fail(Failure::new(FailureKind::Probe, "interrupted"), metrics);
        }
        if ok > 0 && errors <= self.max_errors {
            return ProbeOutcome::pass(metrics);
        }
        let msg = if ok == 0 {
            format!(
                "no request succeeded during the load run; first error: {}",
                first.unwrap_or_default()
            )
        } else {
            format!(
                "{errors} of {} requests failed (at most {} allowed); first error: {}",
                ok + errors,
                self.max_errors,
                first.unwrap_or_default()
            )
        };
        ProbeOutcome::fail(Failure::new(FailureKind::Probe, msg), metrics)
    }
}
