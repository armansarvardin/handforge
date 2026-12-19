//! The build runner (task 7.2).

use std::time::Duration;

use handforge_harness::{BuildStatus, ChallengeTarget, CheckRequest, RunStatus, run_checks};

use crate::common::{Content, manifest_with};

fn broken_crate() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"broken-toy\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("src/main.rs"),
        "fn main() {\n    let x: u32 = \"not a number\";\n}\n",
    )
    .unwrap();
    dir
}

/// Spec: Build step — compilation error. The compiler output is streamed
/// and kept, no checks run, and the run does not pass.
#[test]
fn compilation_error_shows_compiler_output_and_runs_no_checks() {
    let src = broken_crate();
    let c = Content::new();
    c.check("m1", "[[case]]\nid = \"never-runs\"\nargs = []\n");
    let m = manifest_with(
        "broken-toy",
        "target/release/{bin}",
        "broken-toy",
        "cargo build --release --quiet",
        &[("m1", true)],
        "",
    );
    let mut req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "rust",
    );
    req.build_timeout = Duration::from_secs(120);
    let mut streamed = Vec::new();
    let report = run_checks(&req, &mut streamed).unwrap();
    let streamed = String::from_utf8_lossy(&streamed);
    assert!(streamed.contains("mismatched types"), "{streamed}");
    let build = report.build.as_ref().unwrap();
    assert_eq!(build.status, BuildStatus::Failed);
    assert!(build.output.contains("mismatched types"));
    assert!(build.message.contains("exit code 101"), "{}", build.message);
    assert_eq!(report.status, RunStatus::BuildFailed);
    assert!(report.milestones.is_empty());
    assert!(!report.passed());
    assert!(report.text().contains("no checks were run"));
}

#[test]
fn missing_binary_after_a_successful_build_is_a_build_failure() {
    let src = tempfile::tempdir().unwrap();
    let c = Content::new();
    c.check("m1", "[[case]]\nid = \"x\"\n");
    let m = manifest_with(
        "toy",
        "target/release/{bin}",
        "nonexistent",
        "true",
        &[("m1", true)],
        "",
    );
    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "rust",
    );
    let report = run_checks(&req, &mut std::io::sink()).unwrap();
    assert_eq!(report.status, RunStatus::BuildFailed);
    assert!(
        report
            .build
            .unwrap()
            .message
            .contains("target/release/nonexistent does not exist")
    );
}

#[test]
fn build_time_limit_stops_the_build() {
    let src = tempfile::tempdir().unwrap();
    let c = Content::new();
    c.check("m1", "[[case]]\nid = \"x\"\n");
    let m = manifest_with(
        "toy",
        "target/release/{bin}",
        "x",
        "sleep 30",
        &[("m1", true)],
        "",
    );
    let mut req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "rust",
    );
    req.build_timeout = Duration::from_millis(300);
    let report = run_checks(&req, &mut std::io::sink()).unwrap();
    let build = report.build.unwrap();
    assert_eq!(build.status, BuildStatus::TimedOut);
    assert!(build.message.contains("300 ms limit"), "{}", build.message);
    assert_eq!(report.status, RunStatus::BuildFailed);
}
