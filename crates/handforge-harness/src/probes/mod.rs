//! Built-in probes: Rust functions for checks the step DSL cannot express
//! (concurrency, load, protocol codecs, timing). Each probe takes its
//! parameters from TOML and is generic over the protocol, not tied to any
//! particular solution.

mod http;
mod memcached;
mod ratelimit;
mod tcp;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;

use crate::report::Failure;
use crate::subst::Subst;
use crate::upstream::UpstreamSet;

/// Every probe name the harness knows.
pub const PROBES: &[&str] = &[
    "http.concurrent_get",
    "http.load",
    "memcached.text",
    "ratelimit.burst",
    "tcp.concurrent",
    "tcp.load",
];

/// A parsed probe with its parameters.
#[derive(Debug, Clone)]
pub enum ProbeSpec {
    HttpConcurrentGet(http::ConcurrentGet),
    HttpLoad(http::Load),
    MemcachedText(memcached::Script),
    RatelimitBurst(ratelimit::Burst),
    TcpConcurrent(tcp::Concurrent),
    TcpLoad(tcp::Load),
}

fn params<T: DeserializeOwned>(name: &str, table: toml::Table) -> Result<T, String> {
    toml::Value::Table(table)
        .try_into::<T>()
        .map_err(|e| format!("probe {name}: {}", e.message().trim_end()))
}

impl ProbeSpec {
    /// Parses a probe's parameters (the probe table without `name`).
    pub fn parse(name: &str, table: toml::Table) -> Result<ProbeSpec, String> {
        let spec = match name {
            "http.concurrent_get" => ProbeSpec::HttpConcurrentGet(params(name, table)?),
            "http.load" => ProbeSpec::HttpLoad(params(name, table)?),
            "memcached.text" => ProbeSpec::MemcachedText(params(name, table)?),
            "ratelimit.burst" => ProbeSpec::RatelimitBurst(params(name, table)?),
            "tcp.concurrent" => ProbeSpec::TcpConcurrent(params(name, table)?),
            "tcp.load" => ProbeSpec::TcpLoad(params(name, table)?),
            other => {
                return Err(format!(
                    "unknown probe {other:?} (known probes: {})",
                    PROBES.join(", ")
                ));
            }
        };
        spec.validate().map_err(|m| format!("probe {name}: {m}"))?;
        Ok(spec)
    }

    pub fn name(&self) -> &'static str {
        match self {
            ProbeSpec::HttpConcurrentGet(_) => "http.concurrent_get",
            ProbeSpec::HttpLoad(_) => "http.load",
            ProbeSpec::MemcachedText(_) => "memcached.text",
            ProbeSpec::RatelimitBurst(_) => "ratelimit.burst",
            ProbeSpec::TcpConcurrent(_) => "tcp.concurrent",
            ProbeSpec::TcpLoad(_) => "tcp.load",
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            ProbeSpec::HttpConcurrentGet(p) => p.validate(),
            ProbeSpec::HttpLoad(p) => p.validate(),
            ProbeSpec::MemcachedText(p) => p.validate(),
            ProbeSpec::RatelimitBurst(p) => p.validate(),
            ProbeSpec::TcpConcurrent(p) => p.validate(),
            ProbeSpec::TcpLoad(p) => p.validate(),
        }
    }

    /// Load generators (usable as bench workloads).
    pub fn is_load(&self) -> bool {
        matches!(self, ProbeSpec::HttpLoad(_) | ProbeSpec::TcpLoad(_))
    }

    /// The least time the probe needs (its load duration, waits, …).
    pub fn min_duration(&self) -> Duration {
        match self {
            ProbeSpec::HttpLoad(p) => p.total_duration(),
            ProbeSpec::TcpLoad(p) => p.total_duration(),
            ProbeSpec::RatelimitBurst(p) => p.min_duration(),
            ProbeSpec::MemcachedText(p) => p.min_duration(),
            ProbeSpec::HttpConcurrentGet(_) | ProbeSpec::TcpConcurrent(_) => Duration::ZERO,
        }
    }

    /// Upstream names the probe refers to (validated against the file).
    pub fn upstream_refs(&self) -> Vec<&str> {
        match self {
            ProbeSpec::RatelimitBurst(p) => p.upstream.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        match self {
            ProbeSpec::HttpConcurrentGet(p) => p.run(ctx),
            ProbeSpec::HttpLoad(p) => p.run(ctx),
            ProbeSpec::MemcachedText(p) => p.run(ctx),
            ProbeSpec::RatelimitBurst(p) => p.run(ctx),
            ProbeSpec::TcpConcurrent(p) => p.run(ctx),
            ProbeSpec::TcpLoad(p) => p.run(ctx),
        }
    }
}

/// What a probe gets to work with.
pub(crate) struct ProbeCtx<'a> {
    /// The server under test.
    pub addr: SocketAddr,
    /// The case's deadline.
    pub deadline: Instant,
    pub subst: &'a Subst,
    pub upstreams: &'a UpstreamSet,
}

impl ProbeCtx<'_> {
    pub(crate) fn host(&self) -> String {
        self.addr.to_string()
    }
}

/// A probe's result.
#[derive(Debug, Default)]
pub(crate) struct ProbeOutcome {
    pub failure: Option<Failure>,
    pub metrics: BTreeMap<String, f64>,
}

impl ProbeOutcome {
    pub(crate) fn pass(metrics: BTreeMap<String, f64>) -> Self {
        ProbeOutcome {
            failure: None,
            metrics,
        }
    }

    pub(crate) fn fail(failure: Failure, metrics: BTreeMap<String, f64>) -> Self {
        ProbeOutcome {
            failure: Some(failure),
            metrics,
        }
    }
}

/// `duration_s` or `duration_ms` (exactly one; default 10 s).
pub(crate) fn load_duration(
    duration_s: Option<f64>,
    duration_ms: Option<u64>,
) -> Result<Duration, String> {
    match (duration_s, duration_ms) {
        (Some(_), Some(_)) => Err("use either duration_s or duration_ms, not both".into()),
        (Some(s), None) if s.is_finite() && s > 0.0 && s <= 3600.0 => {
            Ok(Duration::from_secs_f64(s))
        }
        (Some(s), None) => Err(format!("duration_s {s} must be between 0 and 3600")),
        (None, Some(0)) => Err("duration_ms must be positive".into()),
        (None, Some(ms)) => Ok(Duration::from_millis(ms)),
        (None, None) => Ok(Duration::from_secs(10)),
    }
}

pub(crate) fn check_range(name: &str, v: u64, lo: u64, hi: u64) -> Result<(), String> {
    if v < lo || v > hi {
        return Err(format!("{name} = {v} must be between {lo} and {hi}"));
    }
    Ok(())
}

/// A meeting point for client threads: every participant arrives (whether
/// it succeeded or not) and waits until all have arrived or the deadline passes.
pub(crate) struct Gate {
    count: Mutex<usize>,
    cv: Condvar,
    total: usize,
}

impl Gate {
    pub(crate) fn new(total: usize) -> Self {
        Gate {
            count: Mutex::new(0),
            cv: Condvar::new(),
            total,
        }
    }

    /// Returns `false` if the deadline passed before everyone arrived.
    pub(crate) fn arrive_and_wait(&self, deadline: Instant) -> bool {
        let mut n = self.count.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        self.cv.notify_all();
        while *n < self.total {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            n = self
                .cv
                .wait_timeout(n, left.min(Duration::from_millis(100)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

/// Latency histogram in microseconds (1 µs to 60 s, 3 significant figures).
pub(crate) fn new_histogram() -> hdrhistogram::Histogram<u64> {
    hdrhistogram::Histogram::new_with_bounds(1, 60_000_000, 3).expect("valid histogram bounds")
}

/// Standard load metrics: `requests`, `errors`, `duration_s`, `rps`,
/// `p50_ms`, `p95_ms`, `p99_ms`, `max_ms`, `mean_ms`.
pub(crate) fn load_metrics(
    h: &hdrhistogram::Histogram<u64>,
    ok: u64,
    errors: u64,
    measured: Duration,
) -> BTreeMap<String, f64> {
    let ms = |us: u64| us as f64 / 1000.0;
    let secs = measured.as_secs_f64().max(1e-9);
    let mut m = BTreeMap::new();
    m.insert("requests".into(), ok as f64);
    m.insert("errors".into(), errors as f64);
    m.insert("duration_s".into(), (secs * 1000.0).round() / 1000.0);
    m.insert("rps".into(), (ok as f64 / secs).round());
    if !h.is_empty() {
        m.insert("p50_ms".into(), ms(h.value_at_quantile(0.50)));
        m.insert("p95_ms".into(), ms(h.value_at_quantile(0.95)));
        m.insert("p99_ms".into(), ms(h.value_at_quantile(0.99)));
        m.insert("max_ms".into(), ms(h.max()));
        m.insert(
            "mean_ms".into(),
            (h.mean() / 1000.0 * 1000.0).round() / 1000.0,
        );
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_probes_and_params_are_rejected() {
        assert!(
            ProbeSpec::parse("x.y", toml::Table::new())
                .unwrap_err()
                .contains("unknown probe")
        );
        let mut t = toml::Table::new();
        t.insert("clients".into(), toml::Value::Integer(0));
        assert!(
            ProbeSpec::parse("http.concurrent_get", t)
                .unwrap_err()
                .contains("clients = 0")
        );
        let mut t = toml::Table::new();
        t.insert("duration_s".into(), toml::Value::Float(1.0));
        t.insert("duration_ms".into(), toml::Value::Integer(5));
        assert!(
            ProbeSpec::parse("http.load", t)
                .unwrap_err()
                .contains("either")
        );
    }

    #[test]
    fn metrics_shape() {
        let mut h = new_histogram();
        for us in [1000u64, 2000, 3000, 4000] {
            h.record(us).unwrap();
        }
        let m = load_metrics(&h, 4, 1, Duration::from_secs(2));
        assert_eq!(m["rps"], 2.0);
        assert_eq!(m["errors"], 1.0);
        assert!((m["max_ms"] - 4.0).abs() < 0.01);
    }

    #[test]
    fn gate_times_out_when_someone_is_missing() {
        let g = Gate::new(2);
        assert!(!g.arrive_and_wait(Instant::now() + Duration::from_millis(30)));
    }
}
