//! `handforge author lint` and `handforge author new`.

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;

const CLEAN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../handforge-content/tests/fixtures/clean-track"
);

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            fs::copy(e.path(), target).unwrap();
        }
    }
}

fn clean_copy() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    copy_dir(Path::new(CLEAN), t.path());
    t
}

fn handforge() -> Command {
    Command::cargo_bin("handforge").unwrap()
}

#[test]
fn clean_track_prints_summary_and_exits_zero() {
    // Scenario: Clean track.
    let t = clean_copy();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint", "."])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "checked 2 challenges in . (1 ready, 0 draft, 1 planned): 0 errors, 0 warnings",
        ));
}

#[test]
fn default_path_is_the_current_track() {
    let t = clean_copy();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .success();
}

#[test]
fn json_findings() {
    // Scenario: JSON findings.
    let t = clean_copy();
    let m = t.path().join("challenges/toy-kv/challenge.toml");
    let s = fs::read_to_string(&m)
        .unwrap()
        .replace("difficulty = 1", "difficulty = 7");
    fs::write(&m, s).unwrap();
    let out = handforge()
        .current_dir(t.path())
        .args(["author", "lint", "--json", "."])
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).expect("stdout is JSON");
    let arr = v.as_array().unwrap();
    assert!(!arr.is_empty());
    for f in arr {
        for k in ["rule", "severity", "path", "line", "message"] {
            assert!(f.get(k).is_some(), "missing {k}: {f}");
        }
    }
    let d = arr
        .iter()
        .find(|f| f["rule"] == "manifest/difficulty-range")
        .unwrap();
    assert_eq!(d["severity"], "error");
    assert_eq!(d["path"], "challenges/toy-kv/challenge.toml");
    assert_eq!(d["line"], 5);
}

#[test]
fn text_findings_use_rule_path_line_message() {
    let t = clean_copy();
    let b = t.path().join("challenges/toy-kv/brief.md");
    let s = fs::read_to_string(&b)
        .unwrap()
        .replace("diagrams/arch.svg", "diagrams/ring.svg");
    fs::write(&b, s).unwrap();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "figure/broken-reference challenges/toy-kv/brief.md:13 error:",
        ))
        .stdout(predicate::str::contains("1 error"));
}

#[test]
fn draft_warnings_exit_zero_and_solution_code_exits_one() {
    let t = clean_copy();
    let m = t.path().join("challenges/toy-kv/challenge.toml");
    let s = fs::read_to_string(&m)
        .unwrap()
        .replace("status = \"ready\"", "status = \"draft\"");
    fs::write(&m, s).unwrap();
    let b = t.path().join("challenges/toy-kv/brief.md");
    let s = fs::read_to_string(&b)
        .unwrap()
        .replace("## Interview angle", "## Interviews");
    fs::write(&b, s).unwrap();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .success()
        .stdout(predicate::str::contains("brief/missing-section"))
        .stdout(predicate::str::contains("warning:"));

    let g = t.path().join("challenges/toy-kv/guide.md");
    let s = fs::read_to_string(&g)
        .unwrap()
        .replace("{ todo!() }", "{ Store { slots: Vec::new() } }");
    fs::write(&g, s).unwrap();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("code/implementation"));
}

#[test]
fn challenge_directory_lints_only_that_challenge() {
    let t = clean_copy();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint", "challenges/toy-kv"])
        .assert()
        .success()
        .stdout(predicate::str::contains("checked 1 challenge in"));
}

#[test]
fn missing_track_is_a_usage_error() {
    let t = tempfile::tempdir().unwrap();
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no track found"));
    handforge()
        .current_dir(t.path())
        .args(["author", "lint", "nope"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("does not exist"));
}

#[test]
fn new_challenge_lints_with_warnings_only() {
    let t = clean_copy();
    handforge()
        .current_dir(t.path())
        .args(["author", "new", "rate-limiter"])
        .assert()
        .success()
        .stdout(predicate::str::contains("created draft challenge"));
    assert!(t.path().join("challenges/rate-limiter/brief.md").is_file());
    handforge()
        .current_dir(t.path())
        .args(["author", "lint"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0 errors"))
        .stdout(predicate::str::contains("track/unreachable-challenge"));

    // Refuses to overwrite; rejects bad ids.
    handforge()
        .current_dir(t.path())
        .args(["author", "new", "rate-limiter"])
        .assert()
        .code(1);
    handforge()
        .current_dir(t.path())
        .args(["author", "new", "Rate_Limiter"])
        .assert()
        .code(2);
}

/// A `PATH` with `typst` on it, if one can be found (CI installs it).
fn typst_path() -> Option<std::ffi::OsString> {
    let path = std::env::var_os("PATH")?;
    if std::env::split_paths(&path).any(|d| d.join("typst").is_file()) {
        return Some(path);
    }
    let local = Path::new("/tmp/hf-typst/root/bin");
    if local.join("typst").is_file() {
        let mut dirs: Vec<_> = std::env::split_paths(&path).collect();
        dirs.push(local.to_path_buf());
        return std::env::join_paths(dirs).ok();
    }
    None
}

#[test]
fn render_without_typst_explains_and_fails() {
    let t = clean_copy();
    let empty = t.path().join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    handforge()
        .current_dir(t.path())
        .env("PATH", &empty)
        .args(["author", "render", "."])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("typst"));
    assert!(!t.path().join("challenges/toy-kv/brief.pdf").exists());
}

#[test]
fn render_builds_brief_and_guide_pdfs_of_ready_challenges() {
    let Some(path) = typst_path() else {
        eprintln!("skipped: typst is not installed");
        return;
    };
    let t = clean_copy();
    handforge()
        .current_dir(t.path())
        .env("PATH", &path)
        .args(["author", "render", ".", "--deny-warnings"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "rendered 2 PDFs: 0 failed, 0 with warnings",
        ));
    for doc in ["brief", "guide"] {
        let pdf = fs::read(t.path().join(format!("challenges/toy-kv/{doc}.pdf"))).unwrap();
        assert!(pdf.starts_with(b"%PDF"), "{doc}.pdf is not a PDF");
    }
    // Planned challenges get no PDFs.
    assert!(!t.path().join("challenges/toy-two/brief.pdf").exists());

    // `--out` and a single challenge directory.
    let out = t.path().join("pdfs");
    handforge()
        .current_dir(t.path())
        .env("PATH", &path)
        .args(["author", "render", "challenges/toy-kv", "--out"])
        .arg(&out)
        .assert()
        .success();
    assert!(out.join("toy-kv/guide.pdf").is_file());
    handforge()
        .current_dir(t.path())
        .env("PATH", &path)
        .args(["author", "render", "challenges/toy-two"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("only ready challenges get PDFs"));
}

#[test]
fn capabilities_lists_supported_harness_kinds() {
    handforge()
        .args(["author", "capabilities"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "supported harness kinds: cli, tcp, http",
        ))
        .stdout(predicate::str::contains(
            "not supported yet: udp, browser, sim",
        ));
    let out = handforge()
        .args(["author", "capabilities", "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["supported"], serde_json::json!(["cli", "tcp", "http"]));
}

/// `<tmp>/curriculum/{pipeline.toml, clean-track/}`.
fn pipeline_copy(config: &str) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let cur = t.path().join("curriculum");
    copy_dir(Path::new(CLEAN), &cur.join("clean-track"));
    fs::write(
        cur.join("pipeline.toml"),
        format!("track = \"clean-track\"\nschedule_start = 2027-01-04\n{config}"),
    )
    .unwrap();
    t
}

#[test]
fn plan_lists_the_next_planned_challenges() {
    let t = pipeline_copy("");
    handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--today", "2027-01-04"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "week 1 of the schedule (started 2027-01-04); target 2 ready challenges, 1 ready",
        ))
        .stdout(predicate::str::contains(
            "plan (schedule): toy-two (week 2)",
        ));
    let out = handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--today", "2027-01-04", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["plan"]["challenges"][0]["id"], "toy-two");
    assert_eq!(v["plan"]["challenges"][0]["branch"], "content/toy-two");
    assert_eq!(v["config"]["model"], "claude-opus-5-5");
}

#[test]
fn plan_stops_at_a_missing_harness_kind() {
    let t = pipeline_copy("");
    let m = t
        .path()
        .join("curriculum/clean-track/challenges/toy-two/challenge.toml");
    let text = fs::read_to_string(&m).unwrap();
    fs::write(
        &m,
        text.replace("summary =", "harness = [\"udp\"]\nsummary ="),
    )
    .unwrap();
    let out = handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--today", "2027-01-04", "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["plan"]["challenges"], serde_json::json!([]));
    assert_eq!(v["plan"]["stop"]["kind"], "harness");
    assert_eq!(
        v["plan"]["stop"]["issue_title"],
        "Content pipeline blocked: harness kind `udp` needed for week 2"
    );
}

#[test]
fn plan_refuses_invalid_configuration_and_skips_when_disabled() {
    let t = pipeline_copy("lead_weeks = -1\n");
    handforge()
        .current_dir(t.path())
        .args(["author", "plan"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("`lead_weeks`"));
    let t = pipeline_copy("enabled = false\n");
    handforge()
        .current_dir(t.path())
        .args(["author", "plan"])
        .assert()
        .success()
        .stdout(predicate::str::contains("the pipeline is disabled"));
    handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--manual", "--today", "2027-01-04"])
        .assert()
        .success()
        .stdout(predicate::str::contains("plan (manual): toy-two (week 2)"));
}

const VERDICTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/verdicts");

fn verify(file: &str, extra: &[&str]) -> std::process::Output {
    handforge()
        .args(["author", "verify-review"])
        .arg(Path::new(VERDICTS).join(file))
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn verify_review_accepts_a_valid_pass() {
    let out = verify("pass.json", &["--challenge", "toy-kv"]);
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.contains("review verdict for `toy-kv`: pass (lowest score 3, 1 issue, 0 blockers)"),
        "{s}"
    );
    assert!(!s.contains("placeholder"), "issue text is never printed");
}

#[test]
fn verify_review_reports_a_failing_verdict() {
    let out = verify("fail.json", &[]);
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.contains("review verdict for `toy-kv`: fail (lowest score 2, 2 issues, 1 blocker)"),
        "{s}"
    );
    assert!(!s.contains("placeholder"));
    let out = verify("fail.json", &["--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["valid"], true);
    assert_eq!(v["verdict"], "fail");
    assert_eq!(v["blockers"], 1);
}

#[test]
fn verify_review_treats_a_malformed_verdict_as_failed() {
    // Scenario: Malformed verdict.
    for file in ["malformed.json", "wrong-shape.json"] {
        let out = verify(file, &[]);
        assert_eq!(out.status.code(), Some(1), "{file}");
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains("malformed review verdict"), "{file}: {s}");
    }
    let out = verify("pass.json", &["--challenge", "gzip"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "a verdict for another challenge fails"
    );
}

#[test]
fn plan_a_revision_run() {
    let t = pipeline_copy("enabled = false\n");
    let out = handforge()
        .current_dir(t.path())
        .args([
            "author", "plan", "--revise", "toy-kv", "--issue", "7", "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["plan"]["trigger"], "revision");
    assert_eq!(v["plan"]["challenges"][0]["id"], "toy-kv");
    assert_eq!(v["plan"]["challenges"][0]["branch"], "content/toy-kv-fix-7");
    assert_eq!(v["plan"]["challenges"][0]["issue"], 7);
    handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--revise", "toy-two", "--issue", "7"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "`toy-two` is planned; revision runs revise ready challenges",
        ));
    handforge()
        .current_dir(t.path())
        .args(["author", "plan", "--revise", "toy-kv"])
        .assert()
        .code(2);
}
