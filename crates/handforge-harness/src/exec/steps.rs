//! The step executor for server cases.

use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::dsl::{HttpExpect, SendData, Step, StepNode};
use crate::matcher::MatchCtx;
use crate::net::{Conn, NetError, Response, build_request, header, read_response};
use crate::process::is_interrupted;
use crate::report::{Failure, FailureKind, Mismatch};
use crate::subst::Subst;
use crate::text::{MAX_VALUE_CHARS, hex, lossy, quoted};
use crate::upstream::UpstreamSet;

pub(crate) struct StepCtx<'a> {
    pub addr: SocketAddr,
    pub deadline: Instant,
    pub timeout_ms: u64,
    pub subst: &'a Subst,
    pub upstreams: &'a UpstreamSet,
    pub fixtures: &'a Path,
}

pub(crate) enum StepAbort {
    Interrupted,
    Fail(Box<Failure>),
}

type Conns = HashMap<String, Conn>;

fn abort(f: Failure) -> StepAbort {
    StepAbort::Fail(Box::new(f))
}

fn fail(kind: FailureKind, msg: impl Into<String>) -> StepAbort {
    abort(Failure::new(kind, msg))
}

/// Runs steps in order. `prefix` numbers nested steps (`4.2.`).
pub(crate) fn run_steps(
    steps: &[StepNode],
    conns: &mut Conns,
    cx: &StepCtx<'_>,
    prefix: &str,
) -> Result<(), StepAbort> {
    for (i, node) in steps.iter().enumerate() {
        if is_interrupted() {
            return Err(StepAbort::Interrupted);
        }
        let num = format!("{prefix}{}", i + 1);
        match run_step(&node.step, conns, cx, &num) {
            Ok(()) => {}
            Err(StepAbort::Fail(mut f)) => {
                if f.step.is_none() {
                    f.step = Some(format!("step {num}: {}", node.step.summary()));
                }
                return Err(StepAbort::Fail(f));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn get<'c>(conns: &'c mut Conns, name: &str) -> Result<&'c mut Conn, StepAbort> {
    conns.get_mut(name).ok_or_else(|| {
        fail(
            FailureKind::Setup,
            format!("connection {name} is not open (add a `connect = \"{name}\"` step first)"),
        )
    })
}

/// Converts a read error into a failure.
fn net_failure(e: NetError, waiting_for: &str, cx: &StepCtx<'_>, sent: &[u8]) -> StepAbort {
    let kind = match &e {
        NetError::Interrupted => return StepAbort::Interrupted,
        NetError::Timeout { .. } => FailureKind::Timeout,
        NetError::Closed { .. } | NetError::Io(_) => FailureKind::Connection,
        NetError::Protocol(_) => FailureKind::Protocol,
    };
    let mut f = Failure::new(kind, e.describe(waiting_for));
    if kind == FailureKind::Timeout {
        f.notes
            .push(format!("the case's time limit is {} ms", cx.timeout_ms));
    }
    if !sent.is_empty() {
        f.request = Some(lossy(sent, MAX_VALUE_CHARS));
    }
    abort(f)
}

fn run_step(step: &Step, conns: &mut Conns, cx: &StepCtx<'_>, num: &str) -> Result<(), StepAbort> {
    let mcx = MatchCtx {
        fixtures: cx.fixtures,
        subst: cx.subst,
    };
    match step {
        Step::Connect { conn } => {
            if conns.contains_key(conn) {
                return Err(fail(
                    FailureKind::Setup,
                    format!("connection {conn} is already open"),
                ));
            }
            let c = Conn::connect(cx.addr, cx.deadline).map_err(|e| {
                fail(
                    FailureKind::Connection,
                    format!(
                        "could not connect to the server on port {}: {e}",
                        cx.addr.port()
                    ),
                )
            })?;
            conns.insert(conn.clone(), c);
            Ok(())
        }
        Step::Send { conn, data } => {
            let c = get(conns, conn)?;
            let bytes = match data {
                SendData::Text(t) => cx.subst.apply(t).into_bytes(),
                SendData::Bytes(b) => b.clone(),
            };
            c.send(&bytes, cx.deadline).map_err(|e| {
                let mut f = Failure::new(
                    FailureKind::Connection,
                    format!(
                        "sending on {conn} failed: {e} (the server may have closed the connection)"
                    ),
                );
                f.request = Some(lossy(&bytes, MAX_VALUE_CHARS));
                abort(f)
            })
        }
        Step::ExpectBytes { conn, bytes } => {
            let c = get(conns, conn)?;
            let sent = c.last_sent.clone();
            let got = c.read_exact_n(bytes.len(), cx.deadline).map_err(|e| {
                net_failure(e, &format!("{} bytes on {conn}", bytes.len()), cx, &sent)
            })?;
            if &got == bytes {
                return Ok(());
            }
            let m = Mismatch {
                subject: format!("bytes on {conn}"),
                matcher: "bytes".into(),
                expected: hex(bytes, 256),
                actual: hex(&got, 256),
                diff: None,
                note: Some(format!(
                    "as text: expected {}, got {}",
                    quoted(bytes, 120),
                    quoted(&got, 120)
                )),
            };
            let mut f = Failure::from_mismatches(vec![m]);
            f.request = (!sent.is_empty()).then(|| lossy(&sent, MAX_VALUE_CHARS));
            Err(abort(f))
        }
        Step::ExpectLine { conn, matcher } => {
            let c = get(conns, conn)?;
            let sent = c.last_sent.clone();
            let line = c
                .read_line(crate::net::MAX_HEAD, cx.deadline)
                .map_err(|e| net_failure(e, &format!("a line on {conn}"), cx, &sent))?;
            let line = line.strip_suffix(b"\n").unwrap_or(&line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            matcher
                .check(&format!("line on {conn}"), line, &mcx)
                .map_err(|m| {
                    let mut f = Failure::from_mismatches(vec![*m]);
                    f.request = (!sent.is_empty()).then(|| lossy(&sent, MAX_VALUE_CHARS));
                    abort(f)
                })
        }
        Step::ExpectHttp { conn, expect } => {
            let c = get(conns, conn)?;
            let sent = c.last_sent.clone();
            let resp = read_response(&mut c.source(cx.deadline), expect.no_body)
                .map_err(|e| net_failure(e, &format!("an HTTP response on {conn}"), cx, &sent))?;
            check_http(expect, &resp, &mcx).map_err(|ms| {
                let mut f = Failure::from_mismatches(ms);
                f.request = (!sent.is_empty()).then(|| lossy(&sent, MAX_VALUE_CHARS));
                abort(f)
            })
        }
        Step::Http(h) => {
            let path = cx.subst.apply(&h.path);
            let headers: Vec<(String, String)> = h
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), cx.subst.apply(v)))
                .collect();
            let body = h
                .body
                .as_deref()
                .map(|b| cx.subst.apply(b))
                .unwrap_or_default();
            let request = build_request(
                &h.method,
                &path,
                &cx.addr.to_string(),
                &headers,
                body.as_bytes(),
                h.conn.is_none(),
            );
            let mut temp = None;
            let conn: &mut Conn = match &h.conn {
                Some(name) => {
                    if !conns.contains_key(name) {
                        let c = Conn::connect(cx.addr, cx.deadline).map_err(|e| {
                            fail(
                                FailureKind::Connection,
                                format!(
                                    "could not connect to the server on port {}: {e}",
                                    cx.addr.port()
                                ),
                            )
                        })?;
                        conns.insert(name.clone(), c);
                    }
                    conns.get_mut(name).expect("inserted above")
                }
                None => temp.insert(Conn::connect(cx.addr, cx.deadline).map_err(|e| {
                    fail(
                        FailureKind::Connection,
                        format!(
                            "could not connect to the server on port {}: {e}",
                            cx.addr.port()
                        ),
                    )
                })?),
            };
            let with_request = |mut f: Failure| {
                f.request = Some(lossy(&request, MAX_VALUE_CHARS));
                abort(f)
            };
            conn.send(&request, cx.deadline).map_err(|e| {
                with_request(Failure::new(
                    FailureKind::Connection,
                    format!("sending the request failed: {e}"),
                ))
            })?;
            let resp = read_response(&mut conn.source(cx.deadline), h.expect.no_body)
                .map_err(|e| net_failure(e, "the HTTP response", cx, &request))?;
            check_http(&h.expect, &resp, &mcx)
                .map_err(|ms| with_request(Failure::from_mismatches(ms)))
        }
        Step::SleepMs(ms) => {
            let until = Instant::now() + Duration::from_millis(*ms);
            if until > cx.deadline {
                return Err(fail(
                    FailureKind::Timeout,
                    format!(
                        "sleeping {ms} ms would pass the case's {} ms time limit",
                        cx.timeout_ms
                    ),
                ));
            }
            while Instant::now() < until {
                if is_interrupted() {
                    return Err(StepAbort::Interrupted);
                }
                std::thread::sleep(
                    until
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(50)),
                );
            }
            Ok(())
        }
        Step::Close { conn } => match conns.remove(conn) {
            Some(c) => {
                c.shutdown();
                Ok(())
            }
            None => Err(fail(
                FailureKind::Setup,
                format!("connection {conn} is not open"),
            )),
        },
        Step::ExpectClosed { conn, within_ms } => {
            let c = get(conns, conn)?;
            let sent = c.last_sent.clone();
            let d = (Instant::now() + Duration::from_millis(*within_ms)).min(cx.deadline);
            match c.wait_closed(d) {
                Ok(()) => {
                    conns.remove(conn);
                    Ok(())
                }
                Err(NetError::Timeout { .. }) => {
                    let mut f = Failure::new(
                        FailureKind::Mismatch,
                        format!(
                            "expected the server to close {conn} within {within_ms} ms, but the connection stayed open"
                        ),
                    );
                    f.request = (!sent.is_empty()).then(|| lossy(&sent, MAX_VALUE_CHARS));
                    Err(abort(f))
                }
                Err(NetError::Protocol(m)) => {
                    let mut f = Failure::new(
                        FailureKind::Mismatch,
                        format!("expected the server to close {conn}, but {m}"),
                    );
                    f.request = (!sent.is_empty()).then(|| lossy(&sent, MAX_VALUE_CHARS));
                    Err(abort(f))
                }
                Err(e) => Err(net_failure(e, &format!("{conn} to close"), cx, &sent)),
            }
        }
        Step::Parallel(branches) => run_parallel(branches, conns, cx, num),
        Step::ExpectUpstream { upstream, requests } => {
            let got = cx.upstreams.get(upstream).map_or(0, |u| u.hits());
            if got == *requests {
                return Ok(());
            }
            Err(abort(Failure::from_mismatches(vec![Mismatch::scalar(
                format!("requests received by upstream {upstream}"),
                requests,
                got,
            )])))
        }
    }
}

/// Connection names a list of steps refers to.
fn conn_names(steps: &[StepNode], out: &mut BTreeSet<String>) {
    for node in steps {
        match &node.step {
            Step::Connect { conn }
            | Step::Send { conn, .. }
            | Step::ExpectBytes { conn, .. }
            | Step::ExpectLine { conn, .. }
            | Step::ExpectHttp { conn, .. }
            | Step::Close { conn }
            | Step::ExpectClosed { conn, .. } => {
                out.insert(conn.clone());
            }
            Step::Http(h) => {
                if let Some(c) = &h.conn {
                    out.insert(c.clone());
                }
            }
            Step::Parallel(branches) => {
                for b in branches {
                    conn_names(b, out);
                }
            }
            Step::SleepMs(_) | Step::ExpectUpstream { .. } => {}
        }
    }
}

/// Each branch takes the open connections it names; a connection may belong
/// to only one branch. Connections opened in a branch stay open afterwards.
fn run_parallel(
    branches: &[Vec<StepNode>],
    conns: &mut Conns,
    cx: &StepCtx<'_>,
    num: &str,
) -> Result<(), StepAbort> {
    let mut maps: Vec<Conns> = (0..branches.len()).map(|_| HashMap::new()).collect();
    let mut owner: HashMap<String, usize> = HashMap::new();
    for (b, branch) in branches.iter().enumerate() {
        let mut names = BTreeSet::new();
        conn_names(branch, &mut names);
        for n in names {
            if let Some(prev) = owner.insert(n.clone(), b)
                && prev != b
            {
                return Err(fail(
                    FailureKind::Setup,
                    format!(
                        "connection {n} is used by parallel branches {} and {}; each branch needs its own connections",
                        prev + 1,
                        b + 1
                    ),
                ));
            }
            if let Some(c) = conns.remove(&n) {
                maps[b].insert(n, c);
            }
        }
    }
    let results: Vec<Result<(), StepAbort>> = std::thread::scope(|s| {
        let handles: Vec<_> = branches
            .iter()
            .zip(maps.iter_mut())
            .enumerate()
            .map(|(b, (branch, map))| {
                let prefix = format!("{num}.{}.", b + 1);
                s.spawn(move || run_steps(branch, map, cx, &prefix))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(fail(FailureKind::Setup, "a parallel branch panicked")))
            })
            .collect()
    });
    for map in maps {
        conns.extend(map);
    }
    let mut first = None;
    for (b, r) in results.into_iter().enumerate() {
        match r {
            Ok(()) => {}
            Err(StepAbort::Interrupted) => return Err(StepAbort::Interrupted),
            Err(StepAbort::Fail(mut f)) => {
                if first.is_none() {
                    f.notes.push(format!("in parallel branch {}", b + 1));
                    first = Some(f);
                }
            }
        }
    }
    match first {
        Some(f) => Err(StepAbort::Fail(f)),
        None => Ok(()),
    }
}

/// Compares a response with the expectation.
fn check_http(
    expect: &HttpExpect,
    resp: &Response,
    mcx: &MatchCtx<'_>,
) -> Result<(), Vec<Mismatch>> {
    let mut ms = Vec::new();
    if let Some(s) = expect.status
        && resp.status != s
    {
        ms.push(Mismatch::scalar("HTTP status", s, resp.status_line()));
    }
    for (name, m) in &expect.headers {
        let subject = format!("header {name}");
        match header(&resp.headers, name) {
            Some(v) => {
                if let Err(mm) = m.check(&subject, v.as_bytes(), mcx) {
                    ms.push(*mm);
                }
            }
            None => ms.push(Mismatch {
                subject,
                matcher: m.kind().to_string(),
                expected: m.describe(),
                actual: String::new(),
                diff: None,
                note: Some(format!("the response has no {name} header")),
            }),
        }
    }
    if let Some(m) = &expect.body
        && let Err(mm) = m.check("body", &resp.body, mcx)
    {
        ms.push(*mm);
    }
    if ms.is_empty() { Ok(()) } else { Err(ms) }
}
