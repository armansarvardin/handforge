//! `ratelimit.burst`: fire a burst of requests at a rate-limiting proxy and
//! count how many it allows and how many it rejects.
//!
//! Timing tolerance: the burst must finish within `window_ms` (otherwise the
//! limiter could legitimately have refilled and the count would mean nothing),
//! and the allowed count may differ from `allowed` by `tolerance`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{ProbeCtx, ProbeOutcome, check_range};
use crate::net::{build_request, header, one_shot};
use crate::process::is_interrupted;
use crate::report::{Failure, FailureKind};

fn one() -> u32 {
    1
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
fn too_many() -> u16 {
    429
}
fn window() -> u64 {
    1_000
}

/// After the burst, wait and check that the limiter lets requests through again.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refill {
    pub wait_ms: u64,
    pub requests: u32,
    pub allowed_min: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Burst {
    /// Requests in the burst.
    pub requests: u32,
    /// How many the limiter should allow.
    pub allowed: u32,
    /// Accept `allowed ± tolerance`.
    #[serde(default)]
    pub tolerance: u32,
    #[serde(default = "root")]
    pub path: String,
    #[serde(default = "get")]
    pub method: String,
    /// Request headers, e.g. an API key the limiter keys on.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Parallel connections firing the burst (1 = back to back).
    #[serde(default = "one")]
    pub concurrency: u32,
    #[serde(default = "ok")]
    pub allowed_status: u16,
    #[serde(default = "too_many")]
    pub rejected_status: u16,
    /// The burst must complete within this many milliseconds.
    #[serde(default = "window")]
    pub window_ms: u64,
    /// A fixture upstream that must receive exactly the allowed requests.
    #[serde(default)]
    pub upstream: Option<String>,
    /// Rejections must carry a `Retry-After` header.
    #[serde(default)]
    pub retry_after: bool,
    #[serde(default)]
    pub refill: Option<Refill>,
}

impl Burst {
    pub(crate) fn validate(&self) -> Result<(), String> {
        check_range("requests", self.requests.into(), 1, 100_000)?;
        check_range(
            "concurrency",
            self.concurrency.into(),
            1,
            u64::from(self.requests.min(1024)),
        )?;
        if self.allowed > self.requests {
            return Err(format!(
                "allowed ({}) cannot exceed requests ({})",
                self.allowed, self.requests
            ));
        }
        if self.allowed_status == self.rejected_status {
            return Err("allowed_status and rejected_status must differ".into());
        }
        if let Some(r) = &self.refill
            && r.allowed_min > r.requests
        {
            return Err("refill.allowed_min cannot exceed refill.requests".into());
        }
        Ok(())
    }

    pub(crate) fn min_duration(&self) -> Duration {
        Duration::from_millis(self.window_ms + self.refill.as_ref().map_or(0, |r| r.wait_ms))
    }

    /// Fires `n` requests over `concurrency` connections; returns
    /// `(status or error, has Retry-After)` per request.
    fn fire(
        &self,
        ctx: &ProbeCtx<'_>,
        n: u32,
        concurrency: u32,
    ) -> Vec<Result<(u16, bool), String>> {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), ctx.subst.apply(v)))
            .collect();
        let req = build_request(
            &self.method,
            &ctx.subst.apply(&self.path),
            &ctx.host(),
            &headers,
            b"",
            true,
        );
        let out = Mutex::new(Vec::with_capacity(n as usize));
        let per = n.div_ceil(concurrency);
        std::thread::scope(|s| {
            for w in 0..concurrency {
                let count = per.min(n.saturating_sub(w * per));
                let (req, out) = (&req, &out);
                s.spawn(move || {
                    for _ in 0..count {
                        if is_interrupted() {
                            return;
                        }
                        let r = one_shot(ctx.addr, req, self.method == "HEAD", ctx.deadline)
                            .map(|r| (r.status, header(&r.headers, "retry-after").is_some()))
                            .map_err(|e| e.describe("the response"));
                        out.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                    }
                });
            }
        });
        out.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let upstream = self.upstream.as_deref().and_then(|u| ctx.upstreams.get(u));
        let hits_before = upstream.map(|u| u.hits());
        let started = Instant::now();
        let results = self.fire(ctx, self.requests, self.concurrency);
        let took = started.elapsed();
        let mut metrics = BTreeMap::new();
        let mut statuses: BTreeMap<u16, u32> = BTreeMap::new();
        let mut errors = Vec::new();
        let mut missing_retry_after = 0u32;
        for r in &results {
            match r {
                Ok((s, ra)) => {
                    *statuses.entry(*s).or_default() += 1;
                    if *s == self.rejected_status && !ra {
                        missing_retry_after += 1;
                    }
                }
                Err(e) => errors.push(e.clone()),
            }
        }
        let allowed = statuses.get(&self.allowed_status).copied().unwrap_or(0);
        let rejected = statuses.get(&self.rejected_status).copied().unwrap_or(0);
        metrics.insert("allowed".into(), f64::from(allowed));
        metrics.insert("rejected".into(), f64::from(rejected));
        metrics.insert("burst_ms".into(), took.as_millis() as f64);
        let fail = |msg: String, metrics: &BTreeMap<String, f64>| {
            let f = Failure::new(FailureKind::Probe, msg).with_note(format!(
                "burst of {} {} {} requests over {} connection(s) took {} ms",
                self.requests,
                self.method,
                self.path,
                self.concurrency,
                took.as_millis()
            ));
            ProbeOutcome::fail(f, metrics.clone())
        };
        if is_interrupted() {
            return fail("interrupted".into(), &metrics);
        }
        if let Some(first) = errors.first() {
            return fail(
                format!(
                    "{} of {} requests got no valid response; first: {first}",
                    errors.len(),
                    self.requests
                ),
                &metrics,
            );
        }
        let others: Vec<String> = statuses
            .iter()
            .filter(|(s, _)| **s != self.allowed_status && **s != self.rejected_status)
            .map(|(s, n)| format!("{s} ×{n}"))
            .collect();
        if !others.is_empty() {
            return fail(
                format!(
                    "expected only {} (allowed) and {} (rejected) responses, also got {}",
                    self.allowed_status,
                    self.rejected_status,
                    others.join(", ")
                ),
                &metrics,
            );
        }
        if took > Duration::from_millis(self.window_ms) {
            return fail(
                format!(
                    "the burst took {} ms, longer than its {} ms window, so the allowed count is not meaningful; the proxy answers too slowly",
                    took.as_millis(),
                    self.window_ms
                ),
                &metrics,
            );
        }
        let (lo, hi) = (
            self.allowed.saturating_sub(self.tolerance),
            self.allowed + self.tolerance,
        );
        if allowed < lo || allowed > hi {
            let expect = if self.tolerance == 0 {
                format!("{}", self.allowed)
            } else {
                format!("{} ± {}", self.allowed, self.tolerance)
            };
            return fail(
                format!(
                    "expected {expect} of {} requests to be allowed, got {allowed} allowed and {rejected} rejected",
                    self.requests
                ),
                &metrics,
            );
        }
        if self.retry_after && missing_retry_after > 0 {
            return fail(
                format!(
                    "{missing_retry_after} of {rejected} rejected responses have no Retry-After header"
                ),
                &metrics,
            );
        }
        if let (Some(u), Some(before)) = (upstream, hits_before) {
            let forwarded = u.hits() - before;
            metrics.insert("forwarded".into(), forwarded as f64);
            if forwarded != u64::from(allowed) {
                return fail(
                    format!(
                        "the upstream received {forwarded} requests but the proxy allowed {allowed}; allowed requests must be forwarded and rejected ones must not"
                    ),
                    &metrics,
                );
            }
        }
        if let Some(refill) = &self.refill {
            let mut left = Duration::from_millis(refill.wait_ms);
            while !left.is_zero() && !is_interrupted() {
                let nap = left.min(Duration::from_millis(50));
                std::thread::sleep(nap);
                left -= nap;
            }
            let again = self.fire(ctx, refill.requests, 1);
            let ok = again
                .iter()
                .filter(|r| matches!(r, Ok((s, _)) if *s == self.allowed_status))
                .count() as u32;
            metrics.insert("refill_allowed".into(), f64::from(ok));
            if ok < refill.allowed_min {
                return fail(
                    format!(
                        "after waiting {} ms, expected at least {} of {} requests to be allowed again, got {ok}",
                        refill.wait_ms, refill.allowed_min, refill.requests
                    ),
                    &metrics,
                );
            }
        }
        ProbeOutcome::pass(metrics)
    }
}
