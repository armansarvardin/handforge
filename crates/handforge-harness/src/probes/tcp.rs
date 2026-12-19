//! `tcp.concurrent` and `tcp.load`: scripted exchanges over raw TCP.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{
    Gate, ProbeCtx, ProbeOutcome, check_range, load_duration, load_metrics, new_histogram,
};
use crate::net::{Conn, NetError};
use crate::process::is_interrupted;
use crate::report::{Failure, FailureKind};
use crate::subst::Subst;
use crate::text::{parse_hex, quoted};

/// One operation of a scripted exchange. Text has placeholders substituted,
/// including `{client}` (the client index).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ExchangeOp {
    /// Send text.
    Send(String),
    /// Send hex bytes.
    SendHex(String),
    /// Read exactly these bytes (as text).
    Expect(String),
    /// Read exactly these bytes (hex).
    ExpectHex(String),
    /// Read one line and compare it, without its line ending.
    ExpectLine(String),
    SleepMs(u64),
}

impl ExchangeOp {
    fn validate(&self) -> Result<(), String> {
        match self {
            ExchangeOp::SendHex(h) | ExchangeOp::ExpectHex(h) => parse_hex(h).map(|_| ()),
            ExchangeOp::Expect(t) if t.is_empty() => Err("expect needs at least one byte".into()),
            _ => Ok(()),
        }
    }

    fn describe(&self) -> String {
        match self {
            ExchangeOp::Send(t) => format!("send {}", quoted(t.as_bytes(), 60)),
            ExchangeOp::SendHex(h) => format!("send_hex {h}"),
            ExchangeOp::Expect(t) => format!("expect {}", quoted(t.as_bytes(), 60)),
            ExchangeOp::ExpectHex(h) => format!("expect_hex {h}"),
            ExchangeOp::ExpectLine(t) => format!("expect_line {}", quoted(t.as_bytes(), 60)),
            ExchangeOp::SleepMs(ms) => format!("sleep_ms {ms}"),
        }
    }
}

/// Runs `ops` on `conn`. On failure returns `(op index, message)`.
fn run_ops(
    conn: &mut Conn,
    ops: &[ExchangeOp],
    subst: &Subst,
    deadline: Instant,
) -> Result<(), (usize, String)> {
    for (i, op) in ops.iter().enumerate() {
        let fail = |m: String| (i, format!("{}: {m}", op.describe()));
        match op {
            ExchangeOp::Send(t) => conn
                .send(subst.apply(t).as_bytes(), deadline)
                .map_err(|e| fail(format!("send failed: {e}")))?,
            ExchangeOp::SendHex(h) => {
                let bytes = parse_hex(h).unwrap_or_default();
                conn.send(&bytes, deadline)
                    .map_err(|e| fail(format!("send failed: {e}")))?
            }
            ExchangeOp::Expect(_) | ExchangeOp::ExpectHex(_) => {
                let want = match op {
                    ExchangeOp::Expect(t) => subst.apply(t).into_bytes(),
                    ExchangeOp::ExpectHex(h) => parse_hex(h).unwrap_or_default(),
                    _ => unreachable!(),
                };
                let got = conn
                    .read_exact_n(want.len(), deadline)
                    .map_err(|e| fail(e.describe("the expected bytes")))?;
                if got != want {
                    return Err(fail(format!(
                        "expected {}, got {}",
                        quoted(&want, 120),
                        quoted(&got, 120)
                    )));
                }
            }
            ExchangeOp::ExpectLine(t) => {
                let want = subst.apply(t);
                let line = conn
                    .read_line(crate::net::MAX_HEAD, deadline)
                    .map_err(|e| fail(e.describe("a line")))?;
                let line = line.strip_suffix(b"\n").unwrap_or(&line);
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                if line != want.as_bytes() {
                    return Err(fail(format!(
                        "expected the line {}, got {}",
                        quoted(want.as_bytes(), 120),
                        quoted(line, 120)
                    )));
                }
            }
            ExchangeOp::SleepMs(ms) => std::thread::sleep(Duration::from_millis(*ms)),
        }
        // A reply that only arrives once the time limit has passed (for
        // example after the other clients gave up) is still too late.
        if Instant::now() > deadline {
            return Err(fail(
                "timed out: the time limit passed during this step".into(),
            ));
        }
    }
    Ok(())
}

fn ten() -> u32 {
    10
}
fn sixteen() -> u32 {
    16
}
fn one() -> u32 {
    1
}
fn yes() -> bool {
    true
}

/// `tcp.concurrent`: `clients` connections are opened first; then every
/// client runs `exchange` (`repeat` times) at the same time. With `hold`
/// (the default) each client keeps its connection open until every client is
/// done, so a server that serves one connection at a time fails.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Concurrent {
    #[serde(default = "ten")]
    pub clients: u32,
    pub exchange: Vec<ExchangeOp>,
    #[serde(default = "one")]
    pub repeat: u32,
    #[serde(default = "yes")]
    pub hold: bool,
}

impl Concurrent {
    pub(crate) fn validate(&self) -> Result<(), String> {
        check_range("clients", self.clients.into(), 1, 1024)?;
        check_range("repeat", self.repeat.into(), 1, 100_000)?;
        if self.exchange.is_empty() {
            return Err("exchange is empty".into());
        }
        self.exchange.iter().try_for_each(ExchangeOp::validate)
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let n = self.clients as usize;
        let connected = Gate::new(n);
        let finished = Gate::new(n);
        let failures = Mutex::new(Vec::<(u32, String)>::new());
        std::thread::scope(|s| {
            for c in 0..self.clients {
                let (connected, finished, failures) = (&connected, &finished, &failures);
                s.spawn(move || {
                    let subst = ctx.subst.with_extra("client", c.to_string());
                    let record = |m: String| {
                        failures
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((c, m))
                    };
                    let mut conn = match Conn::connect(ctx.addr, ctx.deadline) {
                        Ok(conn) => Some(conn),
                        Err(e) => {
                            record(format!("could not connect: {e}"));
                            None
                        }
                    };
                    connected.arrive_and_wait(ctx.deadline);
                    if let Some(conn) = conn.as_mut() {
                        for round in 0..self.repeat {
                            if is_interrupted() {
                                break;
                            }
                            if let Err((i, m)) = run_ops(conn, &self.exchange, &subst, ctx.deadline)
                            {
                                let r = if self.repeat > 1 {
                                    format!("round {}, ", round + 1)
                                } else {
                                    String::new()
                                };
                                record(format!("{r}op {}: {m}", i + 1));
                                // Unblock the server side for the others.
                                conn.shutdown();
                                break;
                            }
                        }
                    }
                    if self.hold {
                        finished.arrive_and_wait(ctx.deadline);
                    }
                    drop(conn);
                });
            }
        });
        let mut failures = failures.into_inner().unwrap_or_else(|e| e.into_inner());
        failures.sort();
        let metrics = std::collections::BTreeMap::from([
            ("clients".to_string(), f64::from(self.clients)),
            ("failed_clients".to_string(), failures.len() as f64),
        ]);
        let Some((c, first)) = failures.first() else {
            return ProbeOutcome::pass(metrics);
        };
        let mut f = Failure::new(
            FailureKind::Probe,
            format!(
                "{} of {} concurrent clients failed; first: client {c}, {first}",
                failures.len(),
                self.clients
            ),
        );
        if self.hold && failures.iter().any(|(_, m)| m.contains("timed out")) {
            f.notes.push(
                "every client keeps its connection open until all are done, so a server that handles one connection at a time stalls here"
                    .into(),
            );
        }
        for (c, m) in failures.iter().skip(1).take(4) {
            f.notes.push(format!("client {c}, {m}"));
        }
        ProbeOutcome::fail(f, metrics)
    }
}

/// `tcp.load`: each of `clients` connections runs `setup` once, then sends
/// `send` and reads exactly `expect`, back to back, for the duration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Load {
    #[serde(default = "sixteen")]
    pub clients: u32,
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub warmup_ms: u64,
    #[serde(default)]
    pub setup: Vec<ExchangeOp>,
    pub send: String,
    pub expect: String,
    #[serde(default)]
    pub max_errors: u64,
}

impl Load {
    pub(crate) fn validate(&self) -> Result<(), String> {
        check_range("clients", self.clients.into(), 1, 4096)?;
        load_duration(self.duration_s, self.duration_ms)?;
        if self.send.is_empty() || self.expect.is_empty() {
            return Err("send and expect must not be empty".into());
        }
        self.setup.iter().try_for_each(ExchangeOp::validate)
    }

    pub(crate) fn total_duration(&self) -> Duration {
        load_duration(self.duration_s, self.duration_ms).unwrap_or_default()
            + Duration::from_millis(self.warmup_ms)
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let duration =
            load_duration(self.duration_s, self.duration_ms).unwrap_or(Duration::from_secs(10));
        let measure_from = Instant::now() + Duration::from_millis(self.warmup_ms);
        let end = measure_from + duration;
        let read_deadline = (end + Duration::from_secs(5)).min(ctx.deadline);
        let results: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..self.clients)
                .map(|c| {
                    s.spawn(move || {
                        let subst = ctx.subst.with_extra("client", c.to_string());
                        let send = subst.apply(&self.send).into_bytes();
                        let expect = subst.apply(&self.expect).into_bytes();
                        let mut h = new_histogram();
                        let (mut ok, mut errors, mut first): (u64, u64, Option<String>) =
                            (0, 0, None);
                        let mut conn: Option<Conn> = None;
                        while Instant::now() < end && !is_interrupted() {
                            if conn.is_none() {
                                match Conn::connect(ctx.addr, read_deadline) {
                                    Ok(mut fresh) => match run_ops(
                                        &mut fresh,
                                        &self.setup,
                                        &subst,
                                        read_deadline,
                                    ) {
                                        Ok(()) => conn = Some(fresh),
                                        Err((i, m)) => {
                                            errors += 1;
                                            first.get_or_insert(format!("setup op {}: {m}", i + 1));
                                            std::thread::sleep(Duration::from_millis(5));
                                            continue;
                                        }
                                    },
                                    Err(e) => {
                                        errors += 1;
                                        first.get_or_insert(format!("could not connect: {e}"));
                                        std::thread::sleep(Duration::from_millis(5));
                                        continue;
                                    }
                                }
                            }
                            let c = conn.as_mut().expect("connected above");
                            let t0 = Instant::now();
                            let res = c
                                .send(&send, read_deadline)
                                .map_err(NetError::Io)
                                .and_then(|()| c.read_exact_n(expect.len(), read_deadline));
                            let measured = t0 >= measure_from;
                            match res {
                                Ok(got) if got == expect => {
                                    if measured {
                                        let _ = h.record(
                                            (t0.elapsed().as_micros().max(1) as u64)
                                                .min(60_000_000),
                                        );
                                        ok += 1;
                                    }
                                }
                                Ok(got) => {
                                    if measured {
                                        errors += 1;
                                    }
                                    first.get_or_insert(format!(
                                        "expected {}, got {}",
                                        quoted(&expect, 80),
                                        quoted(&got, 80)
                                    ));
                                    conn = None;
                                }
                                Err(e) => {
                                    if measured {
                                        errors += 1;
                                    }
                                    first.get_or_insert(e.describe("the response"));
                                    conn = None;
                                }
                            }
                        }
                        (h, ok, errors, first)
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
        if ok > 0 && errors <= self.max_errors && !is_interrupted() {
            return ProbeOutcome::pass(metrics);
        }
        let msg = format!(
            "{errors} of {} operations failed (at most {} allowed); first error: {}",
            ok + errors,
            self.max_errors,
            first.unwrap_or_else(|| "none recorded".into())
        );
        ProbeOutcome::fail(Failure::new(FailureKind::Probe, msg), metrics)
    }
}
