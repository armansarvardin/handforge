//! `handforge author gate`, `author oracle` and `author diagrams` on a
//! throwaway repository: a base commit with a planned catalog entry, and an
//! authoring commit that writes it. The fixture "solutions" are harness test
//! doubles (one-line shell scripts), not challenge solutions.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;

const CLEAN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../handforge-content/tests/fixtures/clean-track"
);

const M1: &str = "[[case]]\nid = \"echo\"\nexplains = \"Prints its first argument.\"\nguide = \"guide.md#milestone-1-store-and-fetch\"\nargs = [\"hello\"]\nexpect.stdout = \"hello\\n\"\n\n[[case]]\nid = \"echo-two\"\nexplains = \"Prints another argument.\"\nguide = \"guide.md#milestone-1-store-and-fetch\"\nargs = [\"two\"]\nexpect.stdout = \"two\\n\"\n";
const M2: &str = "[[case]]\nid = \"upper\"\nexplains = \"Upper-cases with --upper.\"\nguide = \"guide.md#milestone-2-go-faster\"\nargs = [\"--upper\", \"hi\"]\nexpect.stdout = \"HI\\n\"\n";
/// The test double: passes m1 and m2.
const PROGRAM: &str =
    "#!/bin/sh\nif [ \"$1\" = --upper ]; then echo \"$2\" | tr a-z A-Z; exit 0; fi\necho \"$1\"\n";

const D: &str = "curriculum/systems/challenges/toy-kv";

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

fn git(dir: &Path, args: &[&str]) {
    let out = StdCommand::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Fixture {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    reference: PathBuf,
}

impl Fixture {
    fn write(&self, rel: &str, text: &str) {
        let p = self.repo.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let p = self.repo.join(rel);
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains(from), "{rel} lacks {from:?}");
        fs::write(p, t.replacen(from, to, 1)).unwrap();
    }

    fn commit(&self, msg: &str) {
        git(&self.repo, &["add", "-A"]);
        git(&self.repo, &["commit", "-q", "-m", msg]);
    }

    fn gate(&self, extra: &[&str]) -> (bool, serde_json::Value) {
        let mut args = vec!["author", "gate", "--base", "main", "--local", "--json"];
        args.extend_from_slice(extra);
        let out = Command::cargo_bin("handforge")
            .unwrap()
            .current_dir(&self.repo)
            .env("HANDFORGE_REFERENCE", &self.reference)
            .env_remove("HANDFORGE_MMDC")
            .args(&args)
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
        (out.status.success(), v)
    }
}

fn gate_status<'a>(v: &'a serde_json::Value, gate: &str) -> (&'a str, Vec<String>) {
    let g = v["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["gate"] == gate)
        .unwrap_or_else(|| panic!("no gate {gate}"));
    let problems = g["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect();
    (g["status"].as_str().unwrap(), problems)
}

/// Base: `toy-kv` is a planned catalog entry. Head (branch `content/toy-kv`):
/// the full ready package, its reference double in the reference checkout.
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("handforge");
    let track = repo.join("curriculum/systems");
    copy_dir(Path::new(CLEAN), &track);
    fs::write(
        repo.join("curriculum/pipeline.toml"),
        "track = \"systems\"\nschedule_start = 2027-01-04\n",
    )
    .unwrap();
    let t = fs::read_to_string(track.join("track.toml")).unwrap();
    fs::write(
        track.join("track.toml"),
        t.replace("id = \"fixture\"", "id = \"systems\""),
    )
    .unwrap();
    let m = track.join("challenges/toy-kv/challenge.toml");
    let text = fs::read_to_string(&m)
        .unwrap()
        .replace("cargo build --release --quiet", "true")
        .replace("target/release/{bin}", "sh {src}/main.sh");
    // The full package, kept aside while the base commit has only the entry.
    let package = tmp.path().join("package");
    copy_dir(&track.join("challenges/toy-kv"), &package);
    fs::write(package.join("challenge.toml"), &text).unwrap();
    fs::write(package.join("checks/m1.toml"), M1).unwrap();
    fs::write(package.join("checks/m2.toml"), M2).unwrap();
    fs::remove_dir_all(track.join("challenges/toy-kv")).unwrap();
    fs::create_dir_all(track.join("challenges/toy-kv")).unwrap();
    fs::write(
        &m,
        text.replace("status = \"ready\"", "status = \"planned\""),
    )
    .unwrap();
    // A stand-in for the tool's own sources.
    fs::create_dir_all(repo.join("crates/lint")).unwrap();
    fs::write(repo.join("crates/lint/rule.rs"), "// rule\n").unwrap();

    git(&repo, &["init", "-q", "-b", "main"]);
    let f = Fixture {
        repo: repo.clone(),
        reference: tmp.path().join("handforge-reference"),
        _tmp: tmp,
    };
    f.commit("base");
    git(&repo, &["checkout", "-q", "-b", "content/toy-kv"]);
    copy_dir(&package, &track.join("challenges/toy-kv"));
    f.commit("content: author toy-kv");
    let r = f.reference.join("systems/toy-kv");
    fs::create_dir_all(&r).unwrap();
    fs::write(r.join("main.sh"), PROGRAM).unwrap();
    // The dependency policy applies to the reference too.
    fs::write(
        r.join("Cargo.toml"),
        "[package]\nname = \"toy-kv\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::create_dir_all(r.join("src")).unwrap();
    fs::write(r.join("src/main.rs"), "fn main() {}\n").unwrap();
    f
}

#[test]
fn a_complete_authoring_change_passes_every_gate() {
    let f = fixture();
    let (ok, v) = f.gate(&["--challenge", "toy-kv"]);
    for g in ["scope", "harness", "lint", "oracle", "starter", "bundle"] {
        assert_eq!(gate_status(&v, g).0, "pass", "{g}: {v:#}");
    }
    assert!(ok, "{v:#}");
    assert_eq!(v["passed"], true);
    assert_eq!(v["needs_maintainer"], false);
    assert_eq!(v["challenges"], serde_json::json!(["toy-kv"]));
    let oracle = v["gates"][3]["summary"].as_str().unwrap();
    assert_eq!(oracle, "toy-kv reference: 2/2 core cases passed");
    // A render gate whose tools are missing is skipped in --local runs, never failed.
    assert_ne!(gate_status(&v, "render").0, "fail", "{v:#}");
}

#[test]
fn agent_changes_the_difficulty() {
    // Scenario: Agent changes the difficulty.
    let f = fixture();
    f.edit(
        &format!("{D}/challenge.toml"),
        "difficulty = 1",
        "difficulty = 2",
    );
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "scope");
    assert_eq!(status, "fail");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("`difficulty` of `toy-kv` changed from 1 to 2")),
        "{problems:?}"
    );
    assert_eq!(v["needs_maintainer"], false);
}

#[test]
fn agent_edits_a_lint_rule() {
    // Scenario: Agent edits a lint rule.
    let f = fixture();
    f.write("crates/lint/rule.rs", "// a weaker rule\n");
    f.commit("weaken");
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "scope");
    assert_eq!(status, "fail");
    assert!(
        problems.iter().any(|p| p.contains("crates/lint/rule.rs")),
        "{problems:?}"
    );
    assert_eq!(
        v["needs_maintainer"], true,
        "the workflow labels it needs-maintainer"
    );
}

#[test]
fn reference_code_in_the_public_pull_request() {
    // Scenario: Reference code in the public pull request.
    let f = fixture();
    f.write(&format!("{D}/reference/main.rs"), "fn main() {}\n");
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "scope");
    assert_eq!(status, "fail");
    assert!(
        problems.iter().any(|p| p.starts_with("reference-solution")),
        "{problems:?}"
    );
}

#[test]
fn checks_pass_against_the_starter() {
    // Scenario: Checks pass against the starter.
    let f = fixture();
    f.write(&format!("{D}/starters/rust/main.sh"), PROGRAM);
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "starter");
    assert_eq!(status, "fail");
    assert!(
        problems
            .iter()
            .any(|p| p
                .contains("the checks for milestone m1 all pass against the unmodified starter")),
        "{problems:?}"
    );
}

#[test]
fn oracle_fails_a_check() {
    // Scenario: Oracle fails a check.
    let f = fixture();
    fs::write(
        f.reference.join("systems/toy-kv/main.sh"),
        "#!/bin/sh\necho hello\n",
    )
    .unwrap();
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "oracle");
    assert_eq!(status, "fail");
    assert_eq!(
        problems,
        ["toy-kv: core case m1/echo-two fails against the oracle"]
    );
    assert_eq!(
        v["gates"][3]["summary"],
        "toy-kv reference: 1/2 core cases passed"
    );
    // `author oracle` reports the same, by case id only.
    let out = Command::cargo_bin("handforge")
        .unwrap()
        .current_dir(&f.repo)
        .args([
            "author",
            "oracle",
            "toy-kv",
            "--track",
            "curriculum/systems",
            "--reference",
        ])
        .arg(&f.reference)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("failed: m1/echo-two"), "{stdout}");
    assert!(
        !stdout.contains("Prints another argument"),
        "no check text without --details"
    );
}

#[test]
fn missing_reference_checkout_fails_the_oracle() {
    let f = fixture();
    fs::remove_dir_all(&f.reference).unwrap();
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    let (status, problems) = gate_status(&v, "oracle");
    assert_eq!(status, "fail");
    assert!(
        problems[0].contains("the reference solution is missing"),
        "{problems:?}"
    );
}

#[test]
fn external_oracle_with_reference_for() {
    let f = fixture();
    // m1 is proven by an inline external command; nothing needs the reference.
    f.edit(
        &format!("{D}/challenge.toml"),
        "oracle = { kind = \"reference\" }",
        "oracle = { kind = \"external\", command = \"sh -c 'echo \\\"$0\\\"'\", requires = [\"sh\"] }",
    );
    fs::remove_dir_all(&f.reference).unwrap();
    let (ok, v) = f.gate(&[]);
    assert_eq!(gate_status(&v, "oracle").0, "pass", "{v:#}");
    assert!(ok, "{v:#}");
    assert_eq!(
        v["gates"][3]["summary"],
        "toy-kv external (sh): 2/2 core cases passed"
    );
    // A case handed to the reference needs the checkout again.
    f.edit(
        &format!("{D}/challenge.toml"),
        "requires = [\"sh\"]",
        "requires = [\"sh\"], reference_for = [\"m1/echo-two\"]",
    );
    let (ok, v) = f.gate(&[]);
    assert!(!ok);
    assert!(
        gate_status(&v, "oracle").1[0].contains("the reference solution is missing"),
        "{v:#}"
    );
}

#[test]
fn a_change_with_another_challenge_fails_scope_with_challenge() {
    let f = fixture();
    f.write("curriculum/systems/challenges/toy-two/notes.md", "x\n");
    let (_, v) = f.gate(&["--challenge", "toy-kv"]);
    let (status, problems) = gate_status(&v, "scope");
    assert_eq!(status, "fail");
    assert!(
        problems.iter().any(|p| p.starts_with("other-challenge")),
        "{problems:?}"
    );
}

#[test]
fn diagrams_check_reports_a_missing_tool() {
    let f = fixture();
    let out = Command::cargo_bin("handforge")
        .unwrap()
        .current_dir(&f.repo)
        .env("PATH", "/nonexistent")
        .env_remove("HANDFORGE_MMDC")
        .args(["author", "diagrams", "curriculum/systems", "--check"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Mermaid CLI (mmdc) is not installed"),
        "{stdout}"
    );
    assert!(stdout.contains("checked 0 diagrams: 1 failed"), "{stdout}");
}

#[test]
fn oracle_ready_validates_every_ready_challenge() {
    let f = fixture();
    let run = |args: &[&str]| {
        Command::cargo_bin("handforge")
            .unwrap()
            .current_dir(&f.repo)
            .env("HANDFORGE_REFERENCE", &f.reference)
            .args(["author", "oracle"])
            .args(args)
            .output()
            .unwrap()
    };
    // On the content branch, toy-kv is ready and its reference passes.
    let out = run(&["--ready", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let runs = v.as_array().unwrap();
    assert!(runs.iter().any(|r| r["challenge"] == "toy-kv"), "{v:#}");
    let out = run(&["--ready"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("ready challenges pass their oracle"),
        "{text}"
    );
    // A missing reference fails the release check.
    fs::remove_dir_all(f.reference.join("systems/toy-kv")).unwrap();
    assert!(!run(&["--ready"]).status.success());
    // `--ready` and an id are exclusive; one of them is required.
    assert_eq!(run(&["--ready", "toy-kv"]).status.code(), Some(2));
    assert_eq!(run(&[]).status.code(), Some(2));
    // With nothing ready (the base commit), the check passes trivially.
    git(&f.repo, &["checkout", "-q", "main"]);
    let out = run(&["--ready"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("ready challenges pass") || text.contains("no ready challenges"),
        "{text}"
    );
}
