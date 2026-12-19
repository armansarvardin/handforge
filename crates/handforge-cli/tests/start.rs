//! `handforge start`: scaffolding, arcs, overwrite protection and auto-commit.

mod common;

use std::fs;

use common::{Env, bump_docs};
use predicates::prelude::*;

const T0: &str = "2027-01-02T10:00:00Z";

#[test]
fn starting_week_one_in_rust() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0)
        .arg("start")
        .assert()
        .success()
        .stdout(predicate::str::contains("challenges/01-alpha"));
    let dir = env.ws.join("challenges/01-alpha");
    for f in [
        "Cargo.toml",
        "src/main.rs",
        "NOTES.md",
        ".handforge-challenge.toml",
        "llms.txt",
        "AGENTS.md",
        "CLAUDE.md",
        "docs/brief.md",
        "docs/guide.md",
        "docs/diagrams/arch.svg",
    ] {
        assert!(dir.join(f).is_file(), "missing {f}");
    }
    assert_eq!(
        fs::read_to_string(dir.join("src/main.rs")).unwrap(),
        "fn main() {\n    todo!()\n}\n"
    );
    assert!(
        fs::read_to_string(dir.join("Cargo.toml"))
            .unwrap()
            .contains("name = \"alpha\"")
    );
    assert!(
        fs::read_to_string(dir.join("llms.txt"))
            .unwrap()
            .contains("written by a human, by hand")
    );
    let marker = fs::read_to_string(dir.join(".handforge-challenge.toml")).unwrap();
    assert!(marker.contains("challenge = \"alpha\"") && marker.contains("track = \"systems\""));

    // Its own repository with exactly one commit holding every file.
    assert!(dir.join(".git").is_dir());
    assert_eq!(env.git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(env.git(&dir, &["status", "--porcelain"]).trim(), "");
    let started = env.events_of("challenge_started");
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["dir"], "challenges/01-alpha");
    assert_eq!(started[0]["language"], "rust");
}

#[test]
fn no_public_repository_linked_yet() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success().stdout(
        predicate::str::contains("handforge submit")
            .and(predicate::str::contains("handforge repo link"))
            .and(predicate::str::contains("handforge repo create")),
    );
}

#[test]
fn locked_challenge_refused_with_projected_date() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0)
        .args(["start", "kv-proto"])
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("locked")
                .and(predicate::str::contains("Mon 2027-01-18 09:00")),
        );
    assert!(!env.ws.join("challenges/02-kv").exists());
}

#[test]
fn unsupported_language() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0)
        .args(["start", "--lang", "go"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("supported languages: rust"));
    assert!(!env.ws.join("challenges/01-alpha").exists());
}

#[test]
fn starting_twice_is_refused_and_learner_files_survive() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let main = env.ws.join("challenges/01-alpha/src/main.rs");
    fs::write(&main, "fn main() { println!(\"mine\"); }\n").unwrap();
    env.cmd(T0)
        .args(["start", "alpha"])
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("already started")
                .and(predicate::str::contains("--refresh-docs")),
        );
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "fn main() { println!(\"mine\"); }\n"
    );
}

#[test]
fn refreshing_documents_after_a_content_update() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    fs::write(dir.join("src/main.rs"), "fn main() { /* mine */ }\n").unwrap();
    fs::write(dir.join("NOTES.md"), "my notes\n").unwrap();
    fs::write(dir.join("docs/my-sketch.md"), "my sketch\n").unwrap();
    bump_docs(&env.content, "alpha");

    // From inside the challenge directory, without naming it.
    env.cmd_at(T0, &dir.join("src"))
        .args(["start", "--refresh-docs"])
        .assert()
        .success()
        .stdout(predicate::str::contains("refreshed"));
    assert!(
        fs::read_to_string(dir.join("docs/brief.md"))
            .unwrap()
            .contains("Brief v2")
    );
    assert!(
        fs::read_to_string(dir.join("docs/guide.md"))
            .unwrap()
            .contains("Guide v2")
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/main.rs")).unwrap(),
        "fn main() { /* mine */ }\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("NOTES.md")).unwrap(),
        "my notes\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("docs/my-sketch.md")).unwrap(),
        "my sketch\n"
    );
    // Only docs/ changed.
    let changed = env.git(&dir, &["status", "--porcelain"]);
    for line in changed.lines() {
        let path = line[3..].trim();
        assert!(
            path.starts_with("docs/") || path == "src/main.rs" || path == "NOTES.md",
            "unexpected change: {line}"
        );
    }
}

/// Init with room for three active challenges, then start alpha, and reach the
/// week in which `kv-proto` (arc part 1) unlocks.
fn arc_env() -> Env {
    let env = Env::new();
    env.init(&["--max-active", "4"]);
    env.cmd(T0).arg("start").assert().success();
    env
}

#[test]
fn starting_part_two_of_an_arc() {
    let env = arc_env();
    // 01-11 unlocks beta, 01-18 kv-proto, 01-25 kv-persist.
    let t1 = "2027-01-18T10:00:00Z";
    env.cmd(t1).args(["start", "kv-proto"]).assert().success();
    let dir = env.ws.join("challenges/03-kv");
    assert!(dir.join("docs/part-1/brief.md").is_file());
    fs::write(
        dir.join("src/main.rs"),
        "fn main() { /* part one, by hand */ }\n",
    )
    .unwrap();
    env.git(&dir, &["commit", "-qam", "my work"]);
    fs::write(dir.join("src/lib.rs"), "// uncommitted learner file\n").unwrap();
    fs::write(dir.join("NOTES.md"), "edited notes, not committed\n").unwrap();

    let t2 = "2027-01-25T10:00:00Z";
    env.cmd(t2)
        .args(["start", "kv-persist"])
        .assert()
        .success()
        .stdout(predicate::str::contains("part 2"));
    assert!(dir.join("docs/part-2/brief.md").is_file());
    assert!(!env.ws.join("challenges/04-kv-persist").exists());
    assert_eq!(
        fs::read_to_string(dir.join("src/main.rs")).unwrap(),
        "fn main() { /* part one, by hand */ }\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/lib.rs")).unwrap(),
        "// uncommitted learner file\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("NOTES.md")).unwrap(),
        "edited notes, not committed\n"
    );

    // The part-two commit holds only handforge files; learner changes stay uncommitted.
    let files = env.git(&dir, &["show", "--name-only", "--format=", "HEAD"]);
    assert!(
        files
            .lines()
            .all(|f| f.starts_with("docs/part-2/") || f == ".handforge-challenge.toml"),
        "{files}"
    );
    let status = env.git(&dir, &["status", "--porcelain"]);
    assert!(
        status.contains("NOTES.md") && status.contains("src/lib.rs"),
        "{status}"
    );

    let marker = fs::read_to_string(dir.join(".handforge-challenge.toml")).unwrap();
    assert!(marker.contains("challenge = \"kv-persist\"") && marker.contains("\"kv-proto\""));
    let started = env.events_of("challenge_started");
    assert_eq!(started.last().unwrap()["dir"], "challenges/03-kv");
}

#[test]
fn arc_part_without_an_earlier_part_scaffolds_the_base_starter() {
    let env = arc_env();
    let t = "2027-01-25T10:00:00Z";
    env.cmd(t)
        .args(["start", "kv-persist"])
        .assert()
        .success()
        .stderr(predicate::str::contains("no earlier part of the `kv` arc"));
    let dir = env.ws.join("challenges/04-kv");
    assert!(dir.join("src/main.rs").is_file());
    assert!(dir.join("docs/part-2/brief.md").is_file());
}

#[test]
fn auto_commit_creates_the_commit_and_never_pushes() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    let remote = env.home.join("remote.git");
    env.git(
        &env.home,
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
    env.git(&dir, &["push", "-q", "origin", "HEAD:main"]);
    let remote_before = env.git(&remote, &["rev-parse", "main"]);

    // The library call runs git with this process's environment; pin the
    // identity and signing in the repository itself.
    env.git(&dir, &["config", "user.name", "Test Learner"]);
    env.git(&dir, &["config", "user.email", "learner@example.com"]);
    env.git(&dir, &["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("src/main.rs"), "fn main() { /* m2 by hand */ }\n").unwrap();
    let committed = handforge_cli::git::auto_commit(&dir, "http-server", "m2").unwrap();
    assert!(committed);
    assert_eq!(
        env.git(&dir, &["log", "-1", "--format=%s"]).trim(),
        "handforge: http-server m2 passed"
    );
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_before);
    // Nothing new to commit: no empty commit.
    assert!(!handforge_cli::git::auto_commit(&dir, "http-server", "m2").unwrap());
}
