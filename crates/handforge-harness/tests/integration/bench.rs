//! Benchmarks (task 7.10) against the toy HTTP server.

use handforge_harness::{BenchRequest, Bound, HarnessError, RunStatus, run_bench};

use crate::common::{Content, manifest_with, toys};

const BENCH: &str = r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]

[[workload]]
id = "small-get"
milestone = "m2"
explains = "Serves small files under load."
probe = "http.load"
clients = 4
duration_ms = 300
path = "/a.txt"
threshold = { rps = 1, p99_ms = 5000 }

[[workload]]
id = "impossible"
milestone = "m3"
probe = "http.load"
clients = 2
duration_ms = 300
path = "/a.txt"
threshold = { rps = 50000000 }
"#;

fn setup() -> (Content, handforge_core::model::ChallengeManifest) {
    let c = Content::new();
    c.fixture("www/a.txt", b"hello\n")
        .file("bench.toml", BENCH.as_bytes());
    let run = format!("{}/{{bin}}", toys().display());
    let m = manifest_with(
        "toy-http",
        &run,
        "toy-http",
        "true",
        &[("m1", true), ("m2", false), ("m3", false)],
        "bench = \"bench.toml\"",
    );
    for id in ["m1", "m2", "m3"] {
        c.check(id, "[[case]]\nid = \"x\"\nargs = []\n");
    }
    (c, m)
}

/// Spec: Benchmarks — throughput below threshold (the impossible workload)
/// and a passing workload; the report shows measured and required values
/// and gates the performance milestones.
#[test]
fn workloads_report_throughput_latency_and_gate_milestones() {
    let (c, m) = setup();
    let req = BenchRequest::new(c.path(), c.path(), m, "rust");
    let report = run_bench(&req, &mut std::io::sink()).unwrap();
    assert_eq!(report.workloads.len(), 2);
    let ok = &report.workloads[0];
    assert!(ok.passed, "{:#?}", ok);
    for k in ["requests", "rps", "p50_ms", "p95_ms", "p99_ms", "errors"] {
        assert!(ok.metrics.contains_key(k), "missing {k}: {:?}", ok.metrics);
    }
    assert!(ok.metrics["requests"] > 0.0);
    assert_eq!(ok.metrics["errors"], 0.0);
    let slow = &report.workloads[1];
    assert!(!slow.passed);
    let rps = &slow.thresholds[0];
    assert_eq!(
        (rps.metric.as_str(), rps.bound, rps.effective),
        ("rps", Bound::Min, 50_000_000.0)
    );
    assert!(!rps.passed);
    assert_eq!(report.status, RunStatus::Fail);
    assert_eq!(report.milestone_gate("m2"), Some(true));
    assert_eq!(report.milestone_gate("m3"), Some(false));
    assert_eq!(report.milestone_gate("m1"), None);
    let text = report.text();
    assert!(text.contains("FAIL impossible (m3)"), "{text}");
    assert!(
        text.contains("required ≥ 50000000 (50000000 × 1)"),
        "{text}"
    );
    let outcomes = report.outcomes();
    assert_eq!(outcomes[1].workload, "impossible");
    assert!(!outcomes[1].passed);
    assert_eq!(outcomes[1].metrics["scale"], 1.0);
    let json: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    assert_eq!(
        json["workloads"][1]["thresholds"][0]["declared"],
        50_000_000.0
    );
}

/// Spec: Benchmarks — slower machine. With scale 0.5 the effective
/// throughput threshold halves and the report states the scale.
#[test]
fn scale_lowers_throughput_thresholds_and_is_reported() {
    let (c, m) = setup();
    let mut req = BenchRequest::new(c.path(), c.path(), m, "rust");
    req.scale = 0.5;
    req.workloads = Some(vec!["impossible".into()]);
    req.skip_build = true;
    let report = run_bench(&req, &mut std::io::sink()).unwrap();
    assert!(report.build.is_none());
    assert_eq!(report.workloads.len(), 1);
    let t = &report.workloads[0].thresholds[0];
    assert_eq!((t.declared, t.effective), (50_000_000.0, 25_000_000.0));
    let text = report.text();
    assert!(text.contains("bench.scale = 0.5"), "{text}");
    assert!(
        text.contains("required ≥ 25000000 (50000000 × 0.5)"),
        "{text}"
    );
    assert_eq!(report.outcomes()[0].metrics["scale"], 0.5);
}

#[test]
fn bench_request_errors() {
    let (c, m) = setup();
    let mut req = BenchRequest::new(c.path(), c.path(), m.clone(), "rust");
    req.scale = 0.0;
    assert!(matches!(
        run_bench(&req, &mut std::io::sink()),
        Err(HarnessError::InvalidScale(_))
    ));
    req.scale = 1.0;
    req.workloads = Some(vec!["nope".into()]);
    assert!(
        matches!(run_bench(&req, &mut std::io::sink()), Err(HarnessError::UnknownWorkload { workload, .. }) if workload == "nope")
    );
    let mut no_bench = m;
    no_bench.bench = None;
    let req = BenchRequest::new(c.path(), c.path(), no_bench, "rust");
    assert!(matches!(
        run_bench(&req, &mut std::io::sink()),
        Err(HarnessError::NoBench { .. })
    ));
}
