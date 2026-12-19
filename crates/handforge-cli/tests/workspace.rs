//! Workspace initialization, setup, discovery and configuration.

mod common;

use std::fs;

use common::Env;
use predicates::prelude::*;

const T0: &str = "2027-01-02T10:00:00Z";

#[test]
fn fresh_workspace() {
    let env = Env::new();
    env.cmd(T0)
        .args([
            "init",
            env.ws.to_str().unwrap(),
            "--yes",
            "--timezone",
            "UTC",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("unlocked: Build alpha (`alpha`)"));
    for f in [
        "handforge.toml",
        ".handforge/progress.jsonl",
        "README.md",
        "llms.txt",
        "AGENTS.md",
        "CLAUDE.md",
        ".gitignore",
        ".gitattributes",
    ] {
        assert!(env.ws.join(f).is_file(), "missing {f}");
    }
    assert!(env.ws.join("challenges").is_dir());
    assert!(env.ws.join("journal").is_dir());
    let gitignore = fs::read_to_string(env.ws.join(".gitignore")).unwrap();
    assert!(gitignore.lines().any(|l| l == "challenges/"));
    assert!(
        fs::read_to_string(env.ws.join(".gitattributes"))
            .unwrap()
            .contains("progress.jsonl merge=union")
    );

    // One commit containing the files.
    assert_eq!(
        env.git(&env.ws, &["rev-list", "--count", "HEAD"]).trim(),
        "1"
    );
    let tracked = env.git(&env.ws, &["ls-files"]);
    for f in [
        "handforge.toml",
        ".handforge/progress.jsonl",
        "README.md",
        "llms.txt",
        "journal/.gitkeep",
    ] {
        assert!(tracked.lines().any(|l| l == f), "{f} not committed");
    }
    assert_eq!(env.git(&env.ws, &["status", "--porcelain"]).trim(), "");
}

#[test]
fn week_one_is_available_right_after_init() {
    let env = Env::new();
    env.init(&[]);
    let unlocked = env.events_of("challenge_unlocked");
    assert_eq!(unlocked.len(), 1);
    assert_eq!(unlocked[0]["challenge"], "alpha");
    assert_eq!(unlocked[0]["at"], "2027-01-02T10:00:00Z");
    assert_eq!(env.active_ids(T0), ["alpha"]);
}

#[test]
fn events_carry_the_learner_id() {
    let env = Env::new();
    env.init(&[]);
    let cfg: toml::Table =
        toml::from_str(&fs::read_to_string(env.ws.join("handforge.toml")).unwrap()).unwrap();
    let id = cfg["learner"]["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("lrn_"));
    let log = env.log();
    assert!(!log.is_empty());
    assert!(log.iter().all(|e| e["learner"] == id.as_str()));
}

#[test]
fn defaults_accepted() {
    let env = Env::new();
    let ws = env.ws.display().to_string();
    env.cmd(T0)
        .env("TZ", "Europe/Berlin")
        .args(["init", &ws, "--yes"])
        .assert()
        .success();
    let cfg: toml::Table =
        toml::from_str(&fs::read_to_string(env.ws.join("handforge.toml")).unwrap()).unwrap();
    assert_eq!(cfg["track"].as_str(), Some("systems"));
    assert_eq!(cfg["timezone"].as_str(), Some("Europe/Berlin"));
    assert_eq!(cfg["release_day"].as_str(), Some("mon"));
    assert_eq!(cfg["release_time"].as_str(), Some("09:00"));
    assert_eq!(cfg["max_active"].as_integer(), Some(2));
    assert_eq!(cfg["viewer"].as_str(), Some("terminal"));
    assert_eq!(cfg["language"].as_str(), Some("rust"));
    assert_eq!(cfg["guard"].as_str(), Some("tutor"));
    assert_eq!(cfg["learner"]["name"].as_str(), Some("Test Learner"));
}

#[test]
fn flag_override() {
    let env = Env::new();
    env.init(&["--release-day", "sat", "--release-time", "10:00"]);
    let cfg: toml::Table =
        toml::from_str(&fs::read_to_string(env.ws.join("handforge.toml")).unwrap()).unwrap();
    assert_eq!(cfg["release_day"].as_str(), Some("sat"));
    assert_eq!(cfg["release_time"].as_str(), Some("10:00"));
    assert_eq!(cfg["max_active"].as_integer(), Some(2));
    assert_eq!(cfg["viewer"].as_str(), Some("terminal"));
}

#[test]
fn invalid_flag_is_a_usage_error() {
    let env = Env::new();
    let ws = env.ws.display().to_string();
    env.cmd(T0)
        .args(["init", &ws, "--yes", "--release-day", "funday"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("funday").and(predicate::str::contains("mon, tue")));
    assert!(!env.ws.exists());
}

#[test]
fn non_empty_directory_that_is_not_a_workspace() {
    let env = Env::new();
    fs::create_dir_all(&env.ws).unwrap();
    fs::write(env.ws.join("notes.txt"), "mine").unwrap();
    env.cmd(T0)
        .args(["init", env.ws.to_str().unwrap(), "--yes"])
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("not empty").and(predicate::str::contains("handforge.toml")),
        );
    let entries: Vec<_> = fs::read_dir(&env.ws).unwrap().collect();
    assert_eq!(entries.len(), 1);
}

#[test]
fn rerunning_init_restores_deleted_guard_files() {
    let env = Env::new();
    env.init(&[]);
    fs::write(env.ws.join("journal/01-alpha.md"), "my retro").unwrap();
    let cfg_before = fs::read(env.ws.join("handforge.toml")).unwrap();
    let log_before = fs::read(env.ws.join(".handforge/progress.jsonl")).unwrap();
    fs::remove_file(env.ws.join("AGENTS.md")).unwrap();
    fs::remove_file(env.ws.join("llms.txt")).unwrap();

    env.cmd("2027-01-03T10:00:00Z")
        .args(["init", env.ws.to_str().unwrap(), "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("AGENTS.md").and(predicate::str::contains("llms.txt")));
    assert!(env.ws.join("AGENTS.md").is_file());
    assert!(env.ws.join("llms.txt").is_file());
    assert_eq!(fs::read(env.ws.join("handforge.toml")).unwrap(), cfg_before);
    assert_eq!(
        fs::read(env.ws.join(".handforge/progress.jsonl")).unwrap(),
        log_before
    );
    assert_eq!(
        fs::read_to_string(env.ws.join("journal/01-alpha.md")).unwrap(),
        "my retro"
    );
}

#[test]
fn running_inside_a_challenge_directory() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let src = env.ws.join("challenges/01-alpha/src");
    // Upward discovery from a subdirectory of the challenge repository,
    // even with HANDFORGE_WORKSPACE pointing elsewhere.
    let out = env
        .cmd_at(T0, &src)
        .env("HANDFORGE_WORKSPACE", env.home.join("elsewhere"))
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["workspace"], env.ws.display().to_string());
    assert_eq!(v["current_challenge"], "alpha");
}

#[test]
fn workspace_from_env_then_default_path() {
    let env = Env::new();
    // A workspace outside ~/handforge, found through HANDFORGE_WORKSPACE.
    let other = env.home.join("other-ws");
    env.cmd(T0)
        .args([
            "init",
            other.to_str().unwrap(),
            "--yes",
            "--timezone",
            "UTC",
        ])
        .assert()
        .success();
    env.cmd_at(T0, &env.home)
        .env("HANDFORGE_WORKSPACE", &other)
        .args(["status", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains(other.display().to_string()));
    // The default ~/handforge, found from an unrelated directory.
    env.init(&[]);
    let tmp = tempfile::tempdir().unwrap();
    env.cmd_at(T0, tmp.path())
        .args(["status", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains(env.ws.display().to_string()));
}

#[test]
fn no_workspace_anywhere() {
    let env = Env::new();
    let tmp = tempfile::tempdir().unwrap();
    env.cmd_at(T0, tmp.path())
        .arg("status")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("handforge init"));
}

#[test]
fn invalid_weekday_in_config() {
    let env = Env::new();
    env.init(&[]);
    let p = env.ws.join("handforge.toml");
    let s = fs::read_to_string(&p)
        .unwrap()
        .replace("release_day = \"mon\"", "release_day = \"funday\"");
    fs::write(&p, s).unwrap();
    for args in [&["status"][..], &["start"][..], &["next"][..]] {
        env.cmd(T0).args(args).assert().code(2).stderr(
            predicate::str::contains("release_day")
                .and(predicate::str::contains("funday"))
                .and(predicate::str::contains("mon"))
                .and(predicate::str::contains("sun")),
        );
    }
}

#[test]
fn corrupt_progress_line_fails_without_rewriting() {
    let env = Env::new();
    env.init(&[]);
    let p = env.ws.join(".handforge/progress.jsonl");
    let mut s = fs::read_to_string(&p).unwrap();
    s.push_str("{oops\n");
    fs::write(&p, &s).unwrap();
    env.cmd(T0)
        .arg("status")
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "line 3 of .handforge/progress.jsonl",
        ));
    assert_eq!(fs::read_to_string(&p).unwrap(), s);
}

#[test]
fn event_from_a_newer_version_makes_the_log_read_only() {
    let env = Env::new();
    env.init(&[]);
    let p = env.ws.join(".handforge/progress.jsonl");
    let mut s = fs::read_to_string(&p).unwrap();
    s.push_str("{\"v\":2,\"id\":\"01ZZZZZZZZZZZZZZZZZZZZZZZZ\",\"ts\":\"2027-01-02T11:00:00Z\",\"learner\":\"x\",\"type\":\"future_thing\"}\n");
    fs::write(&p, &s).unwrap();
    env.cmd(T0)
        .arg("status")
        .assert()
        .success()
        .stderr(predicate::str::contains("upgrade"));
    env.cmd(T0)
        .args(["pause", "--weeks", "1"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("upgrade"));
    assert_eq!(fs::read_to_string(&p).unwrap(), s);
}
