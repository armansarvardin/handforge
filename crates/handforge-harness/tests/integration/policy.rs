//! The dependency policy (task 7.8).

use std::path::Path;

use handforge_core::model::{DependencyPolicy, PolicyKind};
use handforge_harness::{
    ChallengeTarget, CheckRequest, DepSource, RunStatus, check_dependency_policy, run_checks,
};

use crate::common::{Content, manifest_with};

fn write_crate(dir: &Path, name: &str, deps: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}\n[dev-dependencies]\nproptest = \"1\"\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
}

/// Spec: Dependency policy enforcement — forbidden crate. The run stops
/// before building, names the crate and the reason, and runs no checks.
#[test]
fn forbidden_crate_fails_before_building() {
    let src = tempfile::tempdir().unwrap();
    write_crate(src.path(), "jq-lite", "serde_json = \"1\"\n");
    let c = Content::new();
    c.check("m1", "[[case]]\nid = \"never-runs\"\n");
    let mut m = manifest_with(
        "jq-lite",
        "target/release/{bin}",
        "jq-lite",
        "echo built > built.txt",
        &[("m1", true)],
        "",
    );
    m.languages.get_mut("rust").unwrap().deps = Some(DependencyPolicy {
        policy: PolicyKind::StdOnly,
        allow: vec![],
        reason: "Write the JSON parser yourself.".into(),
    });
    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "rust",
    );
    let report = run_checks(&req, &mut std::io::sink()).unwrap();
    assert_eq!(report.status, RunStatus::PolicyViolation);
    assert!(report.build.is_none(), "the build must not run");
    assert!(!src.path().join("built.txt").exists());
    assert!(report.milestones.is_empty());
    let v = &report.policy.violations;
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].dependency, "serde_json");
    assert_eq!(v[0].package, "jq-lite");
    assert_eq!(v[0].reason, "Write the JSON parser yourself.");
    let text = report.text();
    assert!(
        text.contains("serde_json (in jq-lite): this challenge allows only the standard library"),
        "{text}"
    );
    assert!(
        text.contains("why: Write the JSON parser yourself."),
        "{text}"
    );
    assert_eq!(
        report.verdict(),
        handforge_core::events::Verdict::PolicyViolation
    );
}

/// Spec: Dependency policy enforcement — reusing an earlier challenge.
#[test]
fn path_dependency_on_an_earlier_challenge_is_allowed() {
    let ws = tempfile::tempdir().unwrap();
    let challenges = ws.path().join("challenges");
    write_crate(&challenges.join("04-gzip"), "gzip", "");
    let git = challenges.join("08-git-internals");
    write_crate(
        &git,
        "git-internals",
        "gzip = { path = \"../04-gzip\" }\nhelper = { path = \"crates/helper\" }\n",
    );
    write_crate(&git.join("crates/helper"), "helper", "");
    let policy = DependencyPolicy {
        policy: PolicyKind::StdOnly,
        allow: vec![],
        reason: "Hash and compress by hand.".into(),
    };
    let r = check_dependency_policy(&git, "rust", &policy, Some(&challenges));
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.violations.is_empty(), "{:?}", r.violations);

    // Without the workspace root the same path dependency is outside the project.
    let r = check_dependency_policy(&git, "rust", &policy, None);
    assert_eq!(r.violations.len(), 1);
    assert_eq!(r.violations[0].source, DepSource::Path);
    assert_eq!(r.violations[0].dependency, "gzip");
}

#[test]
fn allowlist_checks_build_dependencies_and_non_member_path_crates() {
    let src = tempfile::tempdir().unwrap();
    write_crate(
        src.path(),
        "app",
        "anyhow = \"1\"\nlocal = { path = \"local\" }\n",
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(src.path().join("Cargo.toml"))
        .and_then(|mut f| {
            std::io::Write::write_all(&mut f, b"\n[build-dependencies]\ncc = \"1\"\n")
        })
        .unwrap();
    write_crate(
        &src.path().join("local"),
        "local",
        "regex = { version = \"1\" }\nanyhow = \"1\"\n",
    );
    let policy = DependencyPolicy {
        policy: PolicyKind::Allowlist,
        allow: vec!["anyhow".into()],
        reason: "No regex crates.".into(),
    };
    let r = check_dependency_policy(src.path(), "rust", &policy, None);
    let found: Vec<(&str, &str)> = r
        .violations
        .iter()
        .map(|v| (v.package.as_str(), v.dependency.as_str()))
        .collect();
    assert_eq!(found, vec![("app", "cc"), ("local", "regex")], "{:?}", r);
}

#[test]
fn unreadable_dependencies_stop_the_run_after_a_successful_build() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("Cargo.toml"), "this is not toml [").unwrap();
    let c = Content::new();
    c.check("m1", "[[case]]\nid = \"x\"\n");
    let mut m = manifest_with("toy", "true", "x", "true", &[("m1", true)], "");
    m.languages.get_mut("rust").unwrap().deps = Some(DependencyPolicy {
        policy: PolicyKind::StdOnly,
        allow: vec![],
        reason: "r".into(),
    });
    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "rust",
    );
    let report = run_checks(&req, &mut std::io::sink()).unwrap();
    assert_eq!(report.status, RunStatus::PolicyViolation);
    assert!(
        report
            .policy
            .error
            .as_ref()
            .unwrap()
            .contains("cargo metadata failed")
    );
}
