//! `handforge check` and `handforge bench` (solution-checking spec, the CLI
//! side; the harness has its own tests).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Env, bench_toml, toy_program};

const NOW: &str = "2027-01-02T11:00:00Z";

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Init, start `alpha` and write a toy program into it.
fn started_alpha(m2: bool) -> (Env, PathBuf) {
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let dir = e.ws.join("challenges/01-alpha");
    fs::write(dir.join("main.sh"), toy_program(m2)).unwrap();
    (e, dir)
}

fn passes(e: &Env) -> Vec<String> {
    e.events_of("milestone_passed")
        .iter()
        .map(|p| {
            format!(
                "{}:{}",
                p["challenge"].as_str().unwrap(),
                p["milestone"].as_str().unwrap()
            )
        })
        .collect()
}

fn check(e: &Env, dir: &Path, args: &[&str]) -> std::process::Output {
    e.cmd_at(NOW, dir).arg("check").args(args).output().unwrap()
}

#[test]
fn first_pass_is_recorded_once() {
    // Scenario: First pass.
    let (e, dir) = started_alpha(false);
    let out = check(&e, &dir, &[]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(stdout(&out).contains("m1: First"), "{}", stdout(&out));
    assert_eq!(passes(&e), vec!["alpha:m1"]);
    let p = &e.events_of("milestone_passed")[0];
    assert_eq!(p["source"], "local");
    assert_eq!(p["content_version"], "dev");
    // m2 is next and fails; m1 runs again as a regression and still passes.
    let out = check(&e, &dir, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(passes(&e), vec!["alpha:m1"]);
    // Running only the passing milestone again records nothing new.
    let out = check(&e, &dir, &["--milestone", "m1"]);
    assert!(out.status.success());
    assert_eq!(passes(&e), vec!["alpha:m1"]);
}

#[test]
fn default_selection_runs_the_next_milestone_then_regressions() {
    // Scenario: Default milestone selection.
    let (e, dir) = started_alpha(false);
    check(&e, &dir, &[]);
    fs::write(dir.join("main.sh"), toy_program(true)).unwrap();
    let out = check(&e, &dir, &[]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    let next = text.find("m2: Second").expect("m2 ran");
    let regression = text
        .find("m1: First (regression)")
        .expect("m1 ran as a regression");
    assert!(next < regression, "{text}");
    assert_eq!(passes(&e), vec!["alpha:m1", "alpha:m2"]);
    assert!(
        text.contains("Local checks never complete a challenge"),
        "{text}"
    );
    assert!(text.contains("handforge submit"), "{text}");
    assert!(e.events_of("challenge_completed").is_empty());
}

#[test]
fn a_regression_warns_and_keeps_the_recorded_pass() {
    // Scenario: Regression.
    let (e, dir) = started_alpha(true);
    check(&e, &dir, &["--all"]);
    assert_eq!(passes(&e), vec!["alpha:m1", "alpha:m2"]);
    fs::write(dir.join("main.sh"), "#!/bin/sh\necho wrong\n").unwrap();
    let out = check(&e, &dir, &[]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains("regression in m1"), "{text}");
    assert_eq!(passes(&e), vec!["alpha:m1", "alpha:m2"]);
    let st = e.status_json(NOW);
    assert!(st.to_string().contains("alpha"), "{st}");
}

#[test]
fn passes_survive_checks_that_changed_in_a_content_update() {
    // Content-distribution: checks changed in an update never revoke passes.
    let (e, dir) = started_alpha(false);
    check(&e, &dir, &[]);
    let m1 = e.content.join("challenges/alpha/checks/m1.toml");
    let text = fs::read_to_string(&m1)
        .unwrap()
        .replace("hello\\n", "hello world\\n");
    fs::write(&m1, text).unwrap();
    let out = check(&e, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("regression in `m1`"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("recorded pass is kept"));
    assert_eq!(passes(&e), vec!["alpha:m1"]);
}

#[test]
fn compilation_error_shows_output_and_runs_no_checks() {
    // Scenario: Compilation error.
    let (e, dir) = started_alpha(true);
    let manifest = e.content.join("challenges/alpha/challenge.toml");
    let text = fs::read_to_string(&manifest).unwrap().replace(
        "build = \"true\"",
        "build = \"sh -c 'echo error: expected one of x >&2; exit 101'\"",
    );
    fs::write(&manifest, text).unwrap();
    let out = check(&e, &dir, &[]);
    assert_eq!(out.status.code(), Some(1));
    let all = format!("{}{}", stdout(&out), stderr(&out));
    assert!(all.contains("error: expected one of x"), "{all}");
    assert!(
        stdout(&out).contains("no checks were run"),
        "{}",
        stdout(&out)
    );
    assert!(passes(&e).is_empty());
}

#[test]
fn json_output_lists_each_case_and_exits_nonzero_on_failure() {
    // Scenario: JSON check output.
    let (e, dir) = started_alpha(false);
    let out = check(&e, &dir, &["--all", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases: Vec<(String, String)> = report["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["cases"].as_array().unwrap().clone())
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        cases,
        vec![
            ("echo".to_string(), "pass".to_string()),
            ("upper".to_string(), "fail".to_string())
        ]
    );
    // --all still records the milestone that passed.
    assert_eq!(passes(&e), vec!["alpha:m1"]);
}

#[test]
fn auto_commit_commits_first_passes_and_never_pushes() {
    // Workspace spec: Milestone passed with auto-commit on.
    let (e, dir) = started_alpha(false);
    let cfg = e.ws.join("handforge.toml");
    let text = fs::read_to_string(&cfg)
        .unwrap()
        .replace("auto_commit = false", "auto_commit = true");
    fs::write(&cfg, text).unwrap();
    let out = check(&e, &dir, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let log = e.git(&dir, &["log", "--format=%s"]);
    assert_eq!(
        log.lines().next(),
        Some("handforge: alpha m1 passed"),
        "{log}"
    );
    assert!(e.git(&dir, &["status", "--porcelain"]).trim().is_empty());
    assert!(e.git(&dir, &["remote"]).trim().is_empty());
    // A second run with nothing new commits nothing.
    check(&e, &dir, &["--milestone", "m1"]);
    assert_eq!(
        e.git(&dir, &["log", "--format=%s"]).lines().count(),
        log.lines().count()
    );
}

#[test]
fn auto_commit_is_off_by_default() {
    let (e, dir) = started_alpha(false);
    check(&e, &dir, &[]);
    let log = e.git(&dir, &["log", "--format=%s"]);
    assert!(!log.contains("passed"), "{log}");
}

#[test]
fn arc_part_two_runs_part_one_core_checks() {
    // Scenario: Part two breaks part one.
    let e = Env::new();
    e.init(&["--max-active", "5"]);
    for (now, _) in [
        ("2027-01-11T10:00:00Z", "beta"),
        ("2027-01-18T10:00:00Z", "kv-proto"),
    ] {
        e.cmd(now).arg("status").assert().success();
    }
    e.cmd("2027-01-18T10:00:00Z")
        .args(["start", "kv-proto"])
        .assert()
        .success();
    e.cmd("2027-01-25T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    e.cmd("2027-01-25T10:00:00Z")
        .args(["start", "kv-persist"])
        .assert()
        .success();
    let dir = e.ws.join("challenges/03-kv");
    assert!(dir.is_dir(), "arc directory");
    fs::write(dir.join("main.sh"), toy_program(false)).unwrap();
    let out = e
        .cmd_at("2027-01-25T11:00:00Z", &dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    let text = stdout(&out);
    assert!(text.contains("regression: kv-proto"), "{text}");
    // Only the checked challenge's own milestones are recorded.
    assert_eq!(passes(&e), vec!["kv-persist:m1"]);
}

#[test]
fn check_needs_a_started_challenge() {
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW)
        .arg("check")
        .assert()
        .code(1)
        .stderr(predicates::str::contains("handforge start"));
    e.cmd(NOW)
        .args(["check", "--challenge", "beta"])
        .assert()
        .code(1)
        .stderr(predicates::str::contains("locked"));
}

// ---- bench ---------------------------------------------------------------

fn has_python() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `beta` unlocked on 2027-01-11, started, with a toy program.
fn started_beta() -> (Env, PathBuf) {
    let e = Env::new();
    e.init(&[]);
    e.cmd("2027-01-11T10:00:00Z")
        .args(["start", "beta"])
        .assert()
        .success();
    let dir = e.ws.join("challenges/02-beta");
    fs::write(dir.join("main.sh"), toy_program(true)).unwrap();
    (e, dir)
}

const LATER: &str = "2027-01-11T11:00:00Z";

#[test]
fn bench_meets_thresholds_and_records_the_performance_milestone() {
    if !has_python() {
        eprintln!("skipped: python3 is not installed");
        return;
    }
    let (e, dir) = started_beta();
    // `check` passes m3's checks but leaves the pass to `bench`.
    let out = e
        .cmd_at(LATER, &dir)
        .args(["check", "--milestone", "m3"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("handforge bench"), "{}", stderr(&out));
    assert!(!passes(&e).contains(&"beta:m3".to_string()));

    let out = e.cmd_at(LATER, &dir).arg("bench").output().unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("root"), "{text}");
    assert!(text.contains("scale"), "{text}");
    assert_eq!(passes(&e), vec!["beta:m3"]);
    let history = fs::read_to_string(e.ws.join(".handforge/bench/beta.jsonl")).unwrap();
    assert_eq!(history.lines().count(), 1);
    let line: serde_json::Value = serde_json::from_str(history.lines().next().unwrap()).unwrap();
    assert_eq!(line["passed"], true);
    assert_eq!(line["scale"], 1.0);
    assert_eq!(line["workloads"][0]["workload"], "root");
    assert!(line["workloads"][0]["metrics"]["rps"].as_f64().unwrap() > 0.0);
}

#[test]
fn bench_below_threshold_fails_and_states_the_scale() {
    // Scenarios: Throughput below threshold, Slower machine.
    if !has_python() {
        eprintln!("skipped: python3 is not installed");
        return;
    }
    let (e, dir) = started_beta();
    fs::write(
        e.content.join("challenges/beta/bench.toml"),
        bench_toml(1_000_000_000.0),
    )
    .unwrap();
    let cfg = e.ws.join("handforge.toml");
    let text = fs::read_to_string(&cfg)
        .unwrap()
        .replace("scale = 1.0 ", "scale = 0.5 ");
    assert!(text.contains("scale = 0.5 "), "{text}");
    fs::write(&cfg, text).unwrap();
    let out = e
        .cmd_at(LATER, &dir)
        .args(["bench", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["scale"], 0.5);
    let text = out.stdout.iter().map(|&b| b as char).collect::<String>();
    assert!(text.contains("500000000"), "{text}");
    assert!(
        stderr(&out).contains("thresholds are not met"),
        "{}",
        stderr(&out)
    );
    assert!(passes(&e).is_empty());
    let history = fs::read_to_string(e.ws.join(".handforge/bench/beta.jsonl")).unwrap();
    assert!(history.contains("\"passed\":false"), "{history}");
}

#[test]
fn bench_needs_a_bench_file() {
    let (e, dir) = started_alpha(true);
    e.cmd_at(NOW, &dir)
        .arg("bench")
        .assert()
        .code(1)
        .stderr(predicates::str::contains("no benchmarks"));
}
