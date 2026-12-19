//! Content distribution: first install, update, checksums, rollback, schema
//! compatibility, offline behaviour and progress safety.

mod common;

use std::fs;

use common::http::{Server, dead_url};
use common::{Env, bump_docs};
use predicates::prelude::*;

const T0: &str = "2027-01-02T10:00:00Z";

fn init_from_release(env: &Env, server: &Server) {
    let ws = env.ws.display().to_string();
    env.cmd_release(T0, &server.base)
        .args(["init", &ws, "--yes", "--timezone", "UTC"])
        .assert()
        .success()
        .stderr(predicate::str::contains("installed content 0.1.0"));
}

#[test]
fn successful_update_rollback_and_untouched_workspace() {
    let env = Env::new();
    let server = Server::start();
    server.publish(&env.content, "0.1.0", None, false);
    init_from_release(&env, &server);
    assert_eq!(env.current_content(), "0.1.0");
    env.cmd_release(T0, &dead_url())
        .arg("start")
        .assert()
        .success();
    let before = env.active_ids(T0);

    bump_docs(&env.content, "alpha");
    bump_docs(&env.content, "gamma");
    server.publish(&env.content, "0.2.0", None, false);
    let out = env
        .cmd_release(T0, &server.base)
        .arg("update")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "installed content 0.2.0 (was 0.1.0)",
        ))
        .stdout(predicate::str::contains(
            "changed: Build alpha (`alpha`): documents",
        ))
        .stdout(predicate::str::contains("--refresh-docs"))
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    // A locked challenge shows its title only.
    assert!(out.contains("changed: Build gamma\n"), "{out}");
    assert!(!out.contains("`gamma`"), "{out}");
    assert_eq!(env.current_content(), "0.2.0");

    // Progress and the workspace copy of the documents are untouched.
    let offline = dead_url();
    assert_eq!(
        env.cmd_release(T0, &offline)
            .args(["status", "--json"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    assert_eq!(env.active_ids(T0), before);
    let guide = fs::read_to_string(env.ws.join("challenges/01-alpha/docs/guide.md")).unwrap();
    assert!(guide.contains("Guide v1"), "{guide}");
    env.cmd_release(T0, &offline)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "handforge start alpha --refresh-docs",
        ));

    env.cmd_release(T0, &server.base)
        .arg("update")
        .assert()
        .success()
        .stdout(predicate::str::contains("content 0.2.0 is up to date"));

    env.cmd_release(T0, &offline)
        .args(["update", "--rollback"])
        .assert()
        .success()
        .stdout(predicate::str::contains("content 0.1.0 is active again"));
    assert_eq!(env.current_content(), "0.1.0");
}

#[test]
fn checksum_mismatch_keeps_the_installed_content() {
    let env = Env::new();
    let server = Server::start();
    server.publish(&env.content, "0.1.0", None, false);
    init_from_release(&env, &server);
    server.publish(&env.content, "0.2.0", None, true);
    env.cmd_release(T0, &server.base)
        .arg("update")
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("checksum mismatch").and(predicate::str::contains("guide.md")),
        );
    assert_eq!(env.current_content(), "0.1.0");
    let left: Vec<String> = fs::read_dir(env.data_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !left
            .iter()
            .any(|n| n == "0.2.0" || n.starts_with(".download")),
        "{left:?}"
    );
}

#[test]
fn bundle_too_new() {
    let env = Env::new();
    let server = Server::start();
    server.publish(&env.content, "0.1.0", None, false);
    init_from_release(&env, &server);
    server.publish(&env.content, "0.2.0", None, false);
    server.publish(&env.content, "0.3.0", Some(99), false);
    env.cmd_release(T0, &server.base)
        .arg("update")
        .assert()
        .success()
        .stdout(predicate::str::contains("installed content 0.2.0"))
        .stdout(predicate::str::contains(
            "0.3.0 is available but needs a newer handforge",
        ));
    assert_eq!(env.current_content(), "0.2.0");
}

#[test]
fn init_offline_without_content() {
    let env = Env::new();
    let ws = env.ws.display().to_string();
    env.cmd_release(T0, &dead_url())
        .args(["init", &ws, "--yes"])
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("online").and(predicate::str::contains("--content <dir>")),
        );
    assert!(!env.ws.exists());
}

#[test]
fn local_directory_source_needs_no_network() {
    let env = Env::new();
    let ws = env.ws.display().to_string();
    let offline = dead_url();
    let content = env.content.display().to_string();
    env.cmd_release(T0, &offline)
        .args([
            "init",
            &ws,
            "--yes",
            "--timezone",
            "UTC",
            "--content-path",
            &content,
        ])
        .assert()
        .success();
    env.cmd_release(T0, &offline)
        .arg("status")
        .assert()
        .success();
    env.cmd_release(T0, &offline)
        .arg("start")
        .assert()
        .success();
    env.cmd_release(T0, &offline)
        .arg("update")
        .assert()
        .success()
        .stdout(predicate::str::contains("local directory"));
    assert!(!env.data_dir().exists());
}

#[test]
fn author_bundle_writes_the_tarball_and_index() {
    let env = Env::new();
    let clean = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../handforge-content/tests/fixtures/clean-track"
    );
    let out = env.home.join("dist");
    env.cmd(T0)
        .args([
            "author",
            "bundle",
            clean,
            "--content-version",
            "content-v0.4.0",
            "--out",
            out.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("handforge-content-0.4.0.tar.gz"));
    assert!(out.join("handforge-content-0.4.0.tar.gz").is_file());
    assert!(out.join("content-index.json").is_file());

    // A lint error publishes nothing.
    let out2 = env.home.join("dist2");
    env.cmd(T0)
        .args([
            "author",
            "bundle",
            env.content.to_str().unwrap(),
            "--content-version",
            "0.1.0",
            "--out",
            out2.to_str().unwrap(),
        ])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("no bundle was written"));
    assert!(!out2.exists());
}

#[test]
fn a_github_token_is_sent_only_when_set_and_a_rate_limit_explains_itself() {
    const LIST: &str = "/repos/armansarvardin/handforge/releases";
    let env = Env::new();
    let server = Server::start();
    server.publish(&env.content, "0.1.0", None, false);
    init_from_release(&env, &server);
    assert_eq!(server.authorizations(LIST), vec![None]);

    env.cmd_release(T0, &server.base)
        .arg("update")
        .env("GH_TOKEN", "fixture-token")
        .assert()
        .success();
    assert_eq!(
        server
            .authorizations(LIST)
            .last()
            .cloned()
            .flatten()
            .as_deref(),
        Some("Bearer fixture-token")
    );

    server.set(
        LIST,
        403,
        b"{\"message\":\"API rate limit exceeded\"}".to_vec(),
    );
    env.cmd_release(T0, &server.base)
        .arg("update")
        .assert()
        .failure()
        .stderr(predicate::str::contains("set GITHUB_TOKEN"));
    assert_eq!(env.current_content(), "0.1.0");
}
