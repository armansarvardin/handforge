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
