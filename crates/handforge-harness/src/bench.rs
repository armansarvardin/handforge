//! Benchmarks: `bench.toml` workloads, HDR latency percentiles, thresholds
//! scaled by `bench.scale`.
//!
//! ## How `scale` works
//!
//! Thresholds are written for a reference machine. `scale` (from
//! `bench.scale` in `handforge.toml`, default `1.0`) adjusts them for the
//! learner's machine, and must be a positive number:
//!
//! - throughput (`rps`, a minimum): effective = declared × scale
//! - latency (`p50_ms`, `p95_ms`, `p99_ms`, `max_ms`, maximums): effective = declared ÷ scale
//!
//! So `scale = 0.5` halves the required throughput and doubles the allowed
//! latency, and `scale = 2.0` makes both twice as strict. Error counts are
//! never scaled (`max_errors` is a probe parameter).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use handforge_core::events::BenchOutcome;
use handforge_core::model::ChallengeManifest;
use serde::{Deserialize, Serialize};
use toml::Spanned;

use crate::build::{BuildOutcome, BuildStatus, Program, run_build};
use crate::dsl::{
    Case, CaseKind, Cx, DEFAULT_SERVER_TIMEOUT_MS, RawFile, ServerOverride, ServerSpec,
    UpstreamSpec, compile_files, compile_upstreams, merge_server, probe_display, validate_server,
};
use crate::error::{DslError, HarnessError};
use crate::exec::{RunEnv, run_case};
use crate::probes::ProbeSpec;
use crate::report::{Failure, RunStatus, render_build_line};
use crate::run::{DEFAULT_BUILD_TIMEOUT, absolute};
use crate::text::human_ms;

/// Declared thresholds of a workload.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thresholds {
    /// Minimum requests (operations) per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p95_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p99_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ms: Option<f64>,
}

impl Thresholds {
    fn entries(&self) -> Vec<(&'static str, Bound, f64)> {
        let mut v = Vec::new();
        if let Some(x) = self.rps {
            v.push(("rps", Bound::Min, x));
        }
        for (name, val) in [
            ("p50_ms", self.p50_ms),
            ("p95_ms", self.p95_ms),
            ("p99_ms", self.p99_ms),
            ("max_ms", self.max_ms),
        ] {
            if let Some(x) = val {
                v.push((name, Bound::Max, x));
            }
        }
        v
    }
}

/// Whether a threshold is a lower or an upper bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    /// The measured value must be at least the threshold (throughput).
    Min,
    /// The measured value must be at most the threshold (latency).
    Max,
}

/// One threshold compared with the measurement.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThresholdCheck {
    pub metric: String,
    pub bound: Bound,
    /// As written in `bench.toml`.
    pub declared: f64,
    /// After applying `scale`.
    pub effective: f64,
    /// `None` when the probe produced no such metric (for example no request succeeded).
    pub measured: Option<f64>,
    pub passed: bool,
}

/// Applies `scale` to the thresholds and compares them with `metrics`
/// (see the module docs for the exact semantics).
pub fn evaluate_thresholds(
    t: &Thresholds,
    metrics: &BTreeMap<String, f64>,
    scale: f64,
) -> Vec<ThresholdCheck> {
    t.entries()
        .into_iter()
        .map(|(metric, bound, declared)| {
            let effective = match bound {
                Bound::Min => declared * scale,
                Bound::Max => declared / scale,
            };
            let measured = metrics.get(metric).copied();
            let passed = match (bound, measured) {
                (Bound::Min, Some(m)) => m >= effective,
                (Bound::Max, Some(m)) => m <= effective,
                (_, None) => false,
            };
            ThresholdCheck {
                metric: metric.to_string(),
                bound,
                declared,
                effective,
                measured,
                passed,
            }
        })
        .collect()
}

/// A parsed `bench.toml`.
#[derive(Debug, Clone)]
pub struct BenchFile {
    pub path: String,
    pub server: Option<ServerSpec>,
    pub upstreams: BTreeMap<String, UpstreamSpec>,
    pub workloads: Vec<Workload>,
}

/// One workload: a load probe and its thresholds.
#[derive(Debug, Clone)]
pub struct Workload {
    pub id: String,
    pub line: usize,
    /// The performance milestone this workload gates.
    pub milestone: Option<String>,
    pub explains: Option<String>,
    pub probe: ProbeSpec,
    pub thresholds: Thresholds,
    /// The workload as a server case (server, files, env, timeout).
    pub case: Case,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBench {
    #[serde(default)]
    server: Option<Spanned<ServerSpec>>,
    #[serde(default)]
    upstream: BTreeMap<String, Spanned<UpstreamSpec>>,
    #[serde(default)]
    workload: Vec<Spanned<toml::Table>>,
}

const RESERVED: &[&str] = &[
    "id",
    "milestone",
    "explains",
    "probe",
    "threshold",
    "files",
    "env",
    "server",
    "timeout_ms",
];

/// Parses a bench file. `path` is only used in messages.
pub fn parse_bench_file(text: &str, path: &str) -> Result<BenchFile, DslError> {
    let cx = Cx::new(path, text);
    let raw: RawBench = toml::from_str(text).map_err(|e| cx.toml_err(&e))?;
    let upstreams = compile_upstreams(&cx, raw.upstream)?;
    let names: BTreeSet<String> = upstreams.keys().cloned().collect();
    let server = match raw.server {
        Some(s) => {
            let line = cx.index.line(s.span().start);
            let s = s.into_inner();
            validate_server(&cx, line, &s, &names)?;
            Some(s)
        }
        None => None,
    };
    let mut workloads = Vec::new();
    let mut seen = BTreeSet::new();
    for w in raw.workload {
        let line = cx.index.line(w.span().start);
        let mut t = w.into_inner();
        let err = |m: String| cx.at_line(line, m);
        let take_str = |t: &mut toml::Table, k: &str| -> Result<Option<String>, DslError> {
            match t.remove(k) {
                None => Ok(None),
                Some(toml::Value::String(s)) => Ok(Some(s)),
                Some(v) => Err(cx.at_line(
                    line,
                    format!("workload `{k}` must be a string, found {}", v.type_str()),
                )),
            }
        };
        let Some(id) = take_str(&mut t, "id")? else {
            return Err(err("a workload needs an `id`".into()));
        };
        if !seen.insert(id.clone()) {
            return Err(err(format!("duplicate workload id {id:?}")));
        }
        let werr = |m: String| cx.at_line(line, format!("workload {id:?}: {m}"));
        let milestone = take_str(&mut t, "milestone")?;
        let explains = take_str(&mut t, "explains")?;
        let Some(probe_name) = take_str(&mut t, "probe")? else {
            return Err(werr("needs `probe` (http.load or tcp.load)".into()));
        };
        let thresholds: Thresholds = match t.remove("threshold") {
            Some(v) => v
                .try_into()
                .map_err(|e: toml::de::Error| werr(format!("threshold: {}", e.message())))?,
            None => {
                return Err(werr(
                    "needs a `threshold` table such as { rps = 20000, p99_ms = 20 }".into(),
                ));
            }
        };
        if thresholds.entries().is_empty() {
            return Err(werr("threshold is empty".into()));
        }
        if let Some((m, _, v)) = thresholds
            .entries()
            .into_iter()
            .find(|(_, _, v)| !(v.is_finite() && *v > 0.0))
        {
            return Err(werr(format!(
                "threshold {m} = {v} must be a positive number"
            )));
        }
        let files: Vec<RawFile> = match t.remove("files") {
            Some(v) => v
                .try_into()
                .map_err(|e: toml::de::Error| werr(format!("files: {}", e.message())))?,
            None => Vec::new(),
        };
        let files = compile_files(files).map_err(&werr)?;
        let env: BTreeMap<String, String> = match t.remove("env") {
            Some(v) => v
                .try_into()
                .map_err(|e: toml::de::Error| werr(format!("env: {}", e.message())))?,
            None => BTreeMap::new(),
        };
        let over: Option<ServerOverride> = match t.remove("server") {
            Some(v) => Some(
                v.try_into()
                    .map_err(|e: toml::de::Error| werr(format!("server: {}", e.message())))?,
            ),
            None => None,
        };
        let timeout_ms: Option<u64> = match t.remove("timeout_ms") {
            Some(v) => Some(
                v.try_into()
                    .map_err(|e: toml::de::Error| werr(format!("timeout_ms: {}", e.message())))?,
            ),
            None => None,
        };
        let Some(server) = merge_server(server.as_ref(), over) else {
            return Err(werr(
                "needs a [server] block (or a workload-level `server`)".into(),
            ));
        };
        validate_server(&cx, line, &server, &names)?;
        let mut display_table = t.clone();
        display_table.insert("name".into(), toml::Value::String(probe_name.clone()));
        let display = probe_display(&display_table);
        debug_assert!(t.keys().all(|k| !RESERVED.contains(&k.as_str())));
        let probe = ProbeSpec::parse(&probe_name, t).map_err(&werr)?;
        if !probe.is_load() {
            return Err(werr(format!(
                "probe {probe_name} is not a load generator; bench workloads use http.load or tcp.load"
            )));
        }
        let min = probe.min_duration().as_millis() as u64;
        let timeout_ms = match timeout_ms {
            Some(t) if t <= min => {
                return Err(werr(format!(
                    "timeout_ms ({t}) must be longer than the load duration ({min} ms)"
                )));
            }
            Some(t) => t,
            None => DEFAULT_SERVER_TIMEOUT_MS.max(min + 10_000),
        };
        let case = Case {
            id: id.clone(),
            line,
            explains: explains.clone(),
            guide: None,
            timeout_ms,
            files,
            env,
            kind: CaseKind::Probe {
                server,
                probe: probe.clone(),
                display,
            },
        };
        workloads.push(Workload {
            id,
            line,
            milestone,
            explains,
            probe,
            thresholds,
            case,
        });
    }
    if workloads.is_empty() {
        return Err(DslError::new(
            path,
            None,
            "the bench file has no [[workload]]",
        ));
    }
    Ok(BenchFile {
        path: path.to_string(),
        server,
        upstreams,
        workloads,
    })
}

/// Reads and parses `content_dir/rel`, checking fixture files exist.
pub fn load_bench_file(content_dir: &Path, rel: &str) -> Result<BenchFile, DslError> {
    let text = std::fs::read_to_string(content_dir.join(rel))
        .map_err(|e| DslError::new(rel, None, format!("cannot read the bench file: {e}")))?;
    let file = parse_bench_file(&text, rel)?;
    for w in &file.workloads {
        for f in &w.case.files {
            if !content_dir.join("fixtures").join(&f.from).exists() {
                return Err(DslError::new(
                    rel,
                    Some(w.line),
                    format!(
                        "workload {:?} uses fixtures/{}, which does not exist",
                        w.id, f.from
                    ),
                ));
            }
        }
    }
    Ok(file)
}

/// Everything [`run_bench`] needs.
#[derive(Debug, Clone)]
pub struct BenchRequest {
    pub source_dir: PathBuf,
    pub content_dir: PathBuf,
    pub manifest: ChallengeManifest,
    pub language: String,
    pub build_timeout: Duration,
    /// `bench.scale`; see the module docs.
    pub scale: f64,
    /// Run only these workloads (all when `None`).
    pub workloads: Option<Vec<String>>,
    /// Skip the build (the caller just built the same source).
    pub skip_build: bool,
}

impl BenchRequest {
    pub fn new(
        source_dir: impl Into<PathBuf>,
        content_dir: impl Into<PathBuf>,
        manifest: ChallengeManifest,
        language: impl Into<String>,
    ) -> Self {
        BenchRequest {
            source_dir: source_dir.into(),
            content_dir: content_dir.into(),
            manifest,
            language: language.into(),
            build_timeout: DEFAULT_BUILD_TIMEOUT,
            scale: 1.0,
            workloads: None,
            skip_build: false,
        }
    }
}

/// The result of one workload.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkloadResult {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explains: Option<String>,
    pub probe: String,
    pub passed: bool,
    pub duration_ms: u64,
    /// Measured: `rps`, `p50_ms`, `p95_ms`, `p99_ms`, `max_ms`, `mean_ms`, `requests`, `errors`, `duration_s`.
    pub metrics: BTreeMap<String, f64>,
    pub thresholds: Vec<ThresholdCheck>,
    /// Why the run itself failed (server did not start, too many errors, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

impl WorkloadResult {
    /// The progress-log form. `metrics` also records the `scale` used.
    pub fn outcome(&self, scale: f64) -> BenchOutcome {
        let mut metrics = self.metrics.clone();
        metrics.insert("scale".into(), scale);
        BenchOutcome {
            workload: self.id.clone(),
            passed: self.passed,
            metrics,
        }
    }
}

/// Everything [`run_bench`] measured.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BenchReport {
    pub challenge: String,
    pub scale: f64,
    pub status: RunStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildOutcome>,
    pub workloads: Vec<WorkloadResult>,
}

impl BenchReport {
    pub fn passed(&self) -> bool {
        self.status == RunStatus::Pass
    }

    /// For the benchmark history.
    pub fn outcomes(&self) -> Vec<BenchOutcome> {
        self.workloads
            .iter()
            .map(|w| w.outcome(self.scale))
            .collect()
    }

    /// The performance-milestone gate: `Some(true)` when every workload tied
    /// to `milestone` passed, `None` when no workload is tied to it.
    pub fn milestone_gate(&self, milestone: &str) -> Option<bool> {
        let ws: Vec<_> = self
            .workloads
            .iter()
            .filter(|w| w.milestone.as_deref() == Some(milestone))
            .collect();
        (!ws.is_empty()).then(|| ws.iter().all(|w| w.passed))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("reports always serialize")
    }

    /// Human rendering: the scale, then per workload the measured and the
    /// required values.
    pub fn render_text(&self, w: &mut dyn Write) -> io::Result<()> {
        if let Some(b) = &self.build {
            render_build_line(b, w)?;
        }
        if self.workloads.is_empty() {
            return Ok(());
        }
        writeln!(
            w,
            "bench.scale = {}: throughput thresholds × {}, latency limits ÷ {}",
            num(self.scale),
            num(self.scale),
            num(self.scale)
        )?;
        for wl in &self.workloads {
            writeln!(w)?;
            let ms = wl
                .milestone
                .as_deref()
                .map(|m| format!(" ({m})"))
                .unwrap_or_default();
            writeln!(
                w,
                "{} {}{ms} — {} ({})",
                if wl.passed { "PASS" } else { "FAIL" },
                wl.id,
                wl.probe,
                human_ms(wl.duration_ms)
            )?;
            if let Some(e) = &wl.explains {
                writeln!(w, "    verifies: {e}")?;
            }
            for t in &wl.thresholds {
                let measured = t.measured.map(num).unwrap_or_else(|| "n/a".into());
                let (op, how) = match t.bound {
                    Bound::Min => ("≥", format!("{} × {}", num(t.declared), num(self.scale))),
                    Bound::Max => ("≤", format!("{} ÷ {}", num(t.declared), num(self.scale))),
                };
                writeln!(
                    w,
                    "    {:<7} measured {:>10}   required {op} {} ({how})   {}",
                    t.metric,
                    measured,
                    num(t.effective),
                    if t.passed { "ok" } else { "FAIL" }
                )?;
            }
            let mut line = String::new();
            for k in ["requests", "errors", "p50_ms", "p95_ms", "p99_ms", "max_ms"] {
                if let Some(v) = wl.metrics.get(k) {
                    let _ = write!(line, "{k} {}  ", num(*v));
                }
            }
            if !line.is_empty() {
                writeln!(w, "    {}", line.trim_end())?;
            }
            if let Some(f) = &wl.failure {
                writeln!(w, "    {}", f.message)?;
                for n in &f.notes {
                    writeln!(w, "    note: {n}")?;
                }
                if let Some(s) = &f.stderr {
                    writeln!(w, "    stderr:")?;
                    for l in s.lines() {
                        writeln!(w, "      {l}")?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn text(&self) -> String {
        let mut buf = Vec::new();
        self.render_text(&mut buf)
            .expect("writing to a Vec cannot fail");
        String::from_utf8_lossy(&buf).into_owned()
    }
}

/// Formats a number without needless decimals: `25000`, `12.35`.
fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Builds the solution (unless `skip_build`) and runs the bench workloads.
pub fn run_bench(req: &BenchRequest, out: &mut dyn Write) -> Result<BenchReport, HarnessError> {
    if !(req.scale.is_finite() && req.scale > 0.0) {
        return Err(HarnessError::InvalidScale(req.scale));
    }
    let manifest = &req.manifest;
    let spec =
        manifest
            .languages
            .get(&req.language)
            .ok_or_else(|| HarnessError::UnknownLanguage {
                challenge: manifest.id.clone(),
                language: req.language.clone(),
                available: manifest
                    .languages
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
            })?;
    let rel = manifest
        .bench
        .as_deref()
        .ok_or_else(|| HarnessError::NoBench {
            challenge: manifest.id.clone(),
        })?;
    let file = load_bench_file(&req.content_dir, rel)?;
    for w in &file.workloads {
        if let Some(m) = &w.milestone
            && manifest.milestone(m).is_none()
        {
            return Err(HarnessError::UnknownMilestone {
                challenge: manifest.id.clone(),
                milestone: m.clone(),
            });
        }
    }
    let selected: Vec<&Workload> = match &req.workloads {
        None => file.workloads.iter().collect(),
        Some(ids) => ids
            .iter()
            .map(|id| {
                file.workloads.iter().find(|w| &w.id == id).ok_or_else(|| {
                    HarnessError::UnknownWorkload {
                        path: rel.to_string(),
                        workload: id.clone(),
                    }
                })
            })
            .collect::<Result<_, _>>()?,
    };
    let mut report = BenchReport {
        challenge: manifest.id.clone(),
        scale: req.scale,
        status: RunStatus::Fail,
        build: None,
        workloads: Vec::new(),
    };

    let program = Program::resolve(spec, &manifest.id, &req.source_dir);
    let mut build = if req.skip_build {
        BuildOutcome {
            command: spec.build.clone(),
            status: BuildStatus::Ok,
            message: "skipped".into(),
            exit_code: None,
            duration_ms: 0,
            output: String::new(),
            output_truncated: false,
        }
    } else {
        run_build(&spec.build, &req.source_dir, req.build_timeout, out)?
    };
    match &program {
        Err(e) if build.ok() => {
            build.status = BuildStatus::Failed;
            build.message = e.clone();
        }
        Ok(p) if build.ok() && p.missing() => {
            build.status = BuildStatus::Failed;
            build.message = format!(
                "the program {} does not exist; check the package or binary name",
                p.display
            );
        }
        _ => {}
    }
    let ok = build.ok();
    if !req.skip_build || !ok {
        report.build = Some(build);
    }
    let program = match program {
        Ok(p) if ok => p,
        _ => {
            report.status = RunStatus::BuildFailed;
            return Ok(report);
        }
    };
    let env = RunEnv {
        program: &program,
        fixtures: absolute(&req.content_dir.join("fixtures")),
    };
    for w in selected {
        let started = Instant::now();
        let result = run_case(&w.case, &file.upstreams, &env)?;
        let thresholds = evaluate_thresholds(&w.thresholds, &result.metrics, req.scale);
        let passed = result.passed() && thresholds.iter().all(|t| t.passed);
        report.workloads.push(WorkloadResult {
            id: w.id.clone(),
            milestone: w.milestone.clone(),
            explains: w.explains.clone(),
            probe: w.probe.name().to_string(),
            passed,
            duration_ms: started.elapsed().as_millis() as u64,
            metrics: result.metrics,
            thresholds,
            failure: result.failure,
        });
    }
    report.status = if report.workloads.iter().all(|w| w.passed) {
        RunStatus::Pass
    } else {
        RunStatus::Fail
    };
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BENCH: &str = r#"
[server]
args = ["--port", "{port}"]

[[workload]]
id = "small-get"
milestone = "m4"
probe = "http.load"
clients = 32
duration_s = 10
path = "/a.txt"
threshold = { rps = 20000, p99_ms = 20 }
"#;

    #[test]
    fn parses_the_design_example() {
        let f = parse_bench_file(BENCH, "bench.toml").unwrap();
        let w = &f.workloads[0];
        assert_eq!(w.id, "small-get");
        assert_eq!(w.line, 5);
        assert_eq!(w.thresholds.rps, Some(20000.0));
        assert_eq!(w.case.timeout_ms, 20_000);
        assert!(matches!(&w.probe, ProbeSpec::HttpLoad(_)));
    }

    #[test]
    fn bench_errors() {
        let e = |t: &str| parse_bench_file(t, "bench.toml").unwrap_err().to_string();
        assert!(e("[server]\n[[workload]]\nid = \"a\"\nprobe = \"http.concurrent_get\"\nthreshold = { rps = 1 }\n").contains("not a load generator"));
        assert!(e("[server]\n[[workload]]\nid = \"a\"\nprobe = \"http.load\"\nthreshold = { rpz = 1 }\n").contains("unknown field `rpz`"));
        assert!(e("[server]\n[[workload]]\nid = \"a\"\nprobe = \"http.load\"\nclientz = 1\nthreshold = { rps = 1 }\n").starts_with("bench.toml:2: workload \"a\": probe http.load: unknown field `clientz`"));
        assert!(
            e("[server]\n[[workload]]\nid = \"a\"\nprobe = \"http.load\"\n")
                .contains("needs a `threshold`")
        );
        assert!(
            e("[[workload]]\nid = \"a\"\nprobe = \"http.load\"\nthreshold = { rps = 1 }\n")
                .contains("needs a [server]")
        );
        assert!(e("[server]\n[[workload]]\nid = \"a\"\nprobe = \"http.load\"\nthreshold = { rps = -1 }\n").contains("positive"));
    }

    #[test]
    fn below_threshold_at_scale_one() {
        // Spec scenario: throughput below threshold.
        let t = Thresholds {
            rps: Some(50_000.0),
            ..Thresholds::default()
        };
        let m = BTreeMap::from([("rps".to_string(), 32_000.0)]);
        let checks = evaluate_thresholds(&t, &m, 1.0);
        assert_eq!(checks.len(), 1);
        assert!(!checks[0].passed);
        assert_eq!(checks[0].effective, 50_000.0);
        assert_eq!(checks[0].measured, Some(32_000.0));
    }

    #[test]
    fn slower_machine_scale_halves_throughput_and_doubles_latency() {
        // Spec scenario: slower machine.
        let t = Thresholds {
            rps: Some(50_000.0),
            p99_ms: Some(20.0),
            ..Thresholds::default()
        };
        let m = BTreeMap::from([("rps".to_string(), 32_000.0), ("p99_ms".to_string(), 30.0)]);
        let checks = evaluate_thresholds(&t, &m, 0.5);
        assert_eq!(checks[0].effective, 25_000.0);
        assert!(checks[0].passed);
        assert_eq!(checks[1].effective, 40.0);
        assert!(checks[1].passed);
        let missing = evaluate_thresholds(&t, &BTreeMap::new(), 1.0);
        assert!(missing.iter().all(|c| !c.passed && c.measured.is_none()));
    }

    #[test]
    fn number_formatting() {
        assert_eq!(num(25000.0), "25000");
        assert_eq!(num(12.345), "12.35");
        assert_eq!(num(0.5), "0.5");
    }
}
