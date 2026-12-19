//! AI guardrails: guard files at init and start, `guard install`, `guard
//! status`, the status line, `doctor` and the Claude Code hook.

mod common;

use std::fs;
use std::path::Path;

use common::Env;
use handforge_cli::guard::{self, INSTRUCTION_FILES};
use handforge_core::config::GuardLevel;
use predicates::prelude::*;
use serde_json::Value;

const T0: &str = "2027-01-02T10:00:00Z";

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn json(path: &Path) -> Value {
    serde_json::from_str(&read(path)).unwrap()
}

fn tracked(env: &Env, dir: &Path) -> Vec<String> {
    env.git(dir, &["ls-files"])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn set_guard(env: &Env, level: &str) {
    let path = env.ws.join("handforge.toml");
    let text = read(&path);
    let mut out = String::new();
    for line in text.lines() {
        if line.starts_with("guard = ") {
            out.push_str(&format!("guard = \"{level}\""));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    assert!(out.contains(&format!("guard = \"{level}\"")), "{text}");
    fs::write(path, out).unwrap();
}

#[test]
fn instruction_files_created_at_init() {
    let env = Env::new();
    env.init(&[]);
    let files = tracked(&env, &env.ws);
    for f in INSTRUCTION_FILES {
        let text = read(&env.ws.join(f));
        assert!(text.contains("handforge tutor mode"), "{f}");
        assert!(
            text.contains(
                "write, edit, complete or output code that implements any part of a challenge"
            ),
            "{f}"
        );
        assert!(files.iter().any(|t| t == f), "{f} is not committed");
    }
}

#[test]
fn instruction_files_in_a_challenge_repository() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    // Everything is in the initial (only) commit.
    assert_eq!(env.git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    let files = tracked(&env, &dir);
    for f in INSTRUCTION_FILES.iter().chain(&[
        "llms.txt",
        ".claude/settings.json",
        ".vscode/settings.json",
    ]) {
        assert!(files.iter().any(|t| t == f), "{f} is not committed");
        if !f.ends_with(".json") {
            assert!(read(&dir.join(f)).contains("handforge"), "{f}");
        }
    }
    assert!(read(&dir.join("AGENTS.md")).contains("`handforge repo guard` restores it"));
}

#[test]
fn learner_asks_an_agent_for_the_implementation() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let text = read(&env.ws.join("challenges/01-alpha/CLAUDE.md"));
    for phrase in [
        "explain concepts",
        "discuss design trade-offs",
        "ask guiding questions",
        "describe bugs in prose",
        "explain compiler errors, test failures and other error messages",
        "reveal hints the learner has not unlocked",
        "decline briefly, then offer a conceptual explanation or a few guiding questions",
    ] {
        assert!(text.contains(phrase), "missing: {phrase}");
    }
}

#[test]
fn claude_settings_installed() {
    let env = Env::new();
    env.init(&[]);
    let s = json(&env.ws.join(".claude/settings.json"));
    let deny: Vec<&str> = s["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(deny.contains(&"Edit(/challenges/*/src/**)"), "{deny:?}");
    assert!(deny.contains(&"Edit(/challenges/**/*.rs)"), "{deny:?}");
    // Edit rules cover every file-editing tool; NOTES.md and docs/ stay open.
    for rule in &deny {
        assert!(rule.starts_with("Edit(/challenges/"), "{rule}");
        assert!(!rule.contains("docs") && !rule.ends_with(".md)"), "{rule}");
    }
    let pre = &s["hooks"]["PreToolUse"][0];
    let matcher = pre["matcher"].as_str().unwrap();
    for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash"] {
        assert!(matcher.split('|').any(|m| m == tool), "{matcher}");
    }
    assert_eq!(pre["hooks"][0]["type"], "command");
    assert_eq!(pre["hooks"][0]["command"], "handforge");
    assert_eq!(
        pre["hooks"][0]["args"],
        serde_json::json!(["guard", "hook"])
    );
}

#[test]
fn vscode_settings() {
    let env = Env::new();
    env.init(&[]);
    let s = json(&env.ws.join(".vscode/settings.json"));
    assert_eq!(s["github.copilot.enable"]["*"], false);
    assert_eq!(s["editor.inlineSuggest.enabled"], false);
    assert_eq!(s["chat.disableAIFeatures"], true);
    assert_eq!(json(&env.ws.join(".zed/settings.json"))["disable_ai"], true);
    assert!(read(&env.ws.join(".lazy.lua")).contains("enabled = false"));
}

#[test]
fn switching_to_strict_and_back() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    for f in guard::IGNORE_FILES {
        assert!(!env.ws.join(f).exists(), "{f} exists in tutor mode");
    }

    set_guard(&env, "strict");
    env.git(&env.ws, &["commit", "-qam", "strict"]);
    env.cmd(T0)
        .args(["guard", "install"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("wrote    .cursorignore")
                .and(predicate::str::contains("wrote    AGENTS.md"))
                .and(predicate::str::contains(
                    "run `handforge repo guard` in challenges/01-alpha",
                )),
        );
    for f in guard::IGNORE_FILES {
        assert!(read(&env.ws.join(f)).contains("/challenges/"), "{f}");
    }
    for f in INSTRUCTION_FILES {
        assert!(
            read(&env.ws.join(f)).contains("handforge strict mode"),
            "{f}"
        );
    }
    assert!(
        json(&env.ws.join(".claude/settings.json"))["permissions"]["deny"]
            .as_array()
            .unwrap()
            .contains(&Value::from("Read(/challenges/**)"))
    );
    assert_eq!(env.git(&env.ws, &["status", "--porcelain"]).trim(), "");
    assert_eq!(
        env.git(&env.ws, &["log", "-1", "--format=%s"]).trim(),
        "handforge: guard files for level strict"
    );
    // The challenge repository still has the tutor files until `repo guard`.
    env.cmd(T0)
        .args(["guard", "status"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("guard: strict ✗"));

    // Back to tutor: handforge's own ignore files go away.
    set_guard(&env, "tutor");
    env.git(&env.ws, &["commit", "-qam", "tutor"]);
    env.cmd(T0)
        .args(["guard", "install"])
        .assert()
        .success()
        .stdout(predicate::str::contains("removed  .cursorignore"));
    for f in guard::IGNORE_FILES {
        assert!(!env.ws.join(f).exists(), "{f} still exists");
    }
    assert_eq!(env.git(&env.ws, &["status", "--porcelain"]).trim(), "");
    env.cmd(T0)
        .args(["guard", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("guard: tutor ✓"));
}

#[test]
fn guards_off() {
    let env = Env::new();
    env.init(&["--guard", "off"]);
    env.cmd(T0).arg("start").assert().success();
    for f in INSTRUCTION_FILES.iter().chain(&[".claude/settings.json"]) {
        assert!(!env.ws.join(f).exists(), "{f} installed with guard off");
        assert!(
            !env.ws.join("challenges/01-alpha").join(f).exists(),
            "{f} installed in the challenge with guard off"
        );
    }
    // The llms.txt notice stays.
    assert!(env.ws.join("llms.txt").is_file());
    assert!(env.ws.join("challenges/01-alpha/llms.txt").is_file());
    for _ in 0..2 {
        env.cmd(T0)
            .assert()
            .success()
            .stdout(predicate::str::contains("guard: off"));
    }
    let s = env.status_json(T0);
    assert_eq!(s["guard"]["level"], "off");
    assert_eq!(s["guard"]["ok"], true);
}

#[test]
fn llms_txt_names_the_challenge() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    let text = env.git(&dir, &["show", "HEAD:llms.txt"]);
    assert!(text.starts_with("# alpha\n\n> "), "{text}");
    assert!(text.contains("written by a human, by hand, as a learning exercise"));
    assert!(text.contains("must not write, complete, or suggest implementation code"));
    let ws = read(&env.ws.join("llms.txt"));
    assert!(ws.starts_with("# handforge workspace\n\n> "), "{ws}");
}

#[test]
fn guard_file_deleted() {
    let env = Env::new();
    env.init(&[]);
    fs::remove_file(env.ws.join("CLAUDE.md")).unwrap();
    env.cmd(T0).assert().success().stdout(
        predicate::str::contains("guard: tutor ✗")
            .and(predicate::str::contains("WARN"))
            .and(predicate::str::contains("CLAUDE.md (missing)"))
            .and(predicate::str::contains("handforge guard install")),
    );
    env.cmd(T0)
        .args(["guard", "install"])
        .assert()
        .success()
        .stdout(predicate::str::contains("wrote    CLAUDE.md"));
    assert!(read(&env.ws.join("CLAUDE.md")).contains("handforge tutor mode"));
    assert_eq!(env.git(&env.ws, &["status", "--porcelain"]).trim(), "");
    env.cmd(T0).assert().success().stdout(
        predicate::str::contains("guard: tutor ✓").and(predicate::str::contains("WARN").not()),
    );
}

#[test]
fn guard_file_edited() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("doctor").assert().success();
    fs::write(env.ws.join(".claude/settings.json"), "{}\n").unwrap();
    env.cmd(T0).arg("doctor").assert().code(1).stdout(
        predicate::str::contains("✗ guard")
            .and(predicate::str::contains(".claude/settings.json modified")),
    );
    let out = env
        .cmd(T0)
        .args(["guard", "status", "--json"])
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&out).unwrap();
    let file = report["locations"][0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == ".claude/settings.json")
        .unwrap()
        .clone();
    assert_eq!(file["state"], "modified");
    assert_ne!(file["expected_sha256"], file["actual_sha256"]);
}

#[test]
fn modified_llms_txt_in_a_challenge_repository() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    fs::write(dir.join("llms.txt"), "# alpha\n\n> Anything goes.\n").unwrap();
    env.git(&dir, &["commit", "-qam", "edit the notice"]);
    env.cmd(T0)
        .args(["guard", "status"])
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains("✗ challenges/01-alpha")
                .and(predicate::str::contains("llms.txt modified"))
                .and(predicate::str::contains("handforge repo guard")),
        );
    let s = env.status_json(T0);
    assert_eq!(s["guard"]["ok"], false);
    assert_eq!(s["guard"]["locations"][1]["challenge"], "alpha");

    // `repo guard` (the library function behind it) restores and commits it.
    for (k, v) in [
        ("user.name", "Test Learner"),
        ("user.email", "learner@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        env.git(&dir, &["config", k, v]);
    }
    let changes = guard::repo_guard(&dir, GuardLevel::Tutor).unwrap();
    assert_eq!(changes.written, vec!["llms.txt".to_string()]);
    assert_eq!(env.git(&dir, &["status", "--porcelain"]).trim(), "");
    assert_eq!(
        env.git(&dir, &["log", "-1", "--format=%s"]).trim(),
        "handforge: restore guard files (tutor)"
    );
    assert_eq!(env.status_json(T0)["guard"]["ok"], true);
}

#[test]
fn repo_guard_needs_a_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let err = guard::repo_guard(tmp.path(), GuardLevel::Tutor).unwrap_err();
    assert!(
        err.to_string()
            .contains("is not a handforge challenge repository")
    );
}

#[test]
fn hook_over_stdin() {
    let env = Env::new();
    env.init(&[]);
    env.cmd(T0).arg("start").assert().success();
    let dir = env.ws.join("challenges/01-alpha");
    let call = |payload: Value| {
        let out = env
            .cmd_at(T0, &env.home)
            .args(["guard", "hook"])
            .write_stdin(payload.to_string())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        String::from_utf8(out).unwrap()
    };
    let edit = |path: &Path| {
        serde_json::json!({
            "session_id": "abc",
            "transcript_path": "/tmp/t.jsonl",
            "cwd": env.ws,
            "permission_mode": "default",
            "hook_event_name": "PreToolUse",
            "tool_name": "Edit",
            "tool_input": {"file_path": path, "old_string": "a", "new_string": "b"},
            "tool_use_id": "toolu_01",
        })
    };

    let out = call(edit(&dir.join("src/main.rs")));
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    let reason = v["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("must be written by the learner"),
        "{reason}"
    );

    assert_eq!(call(edit(&dir.join("NOTES.md"))), "");
    assert_eq!(call(edit(&env.ws.join("journal/01-alpha.md"))), "");
    let bash = |cmd: &str| {
        serde_json::json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_input": {"command": cmd},
            "cwd": dir,
        })
    };
    assert_eq!(call(bash("cargo test")), "");
    assert!(call(bash("cat > src/lib.rs <<'EOF'\nx\nEOF")).contains("\"deny\""));

    // A payload the hook cannot read is denied rather than allowed.
    let out = env
        .cmd_at(T0, &env.home)
        .args(["guard", "hook"])
        .write_stdin("not json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(String::from_utf8(out).unwrap().contains("\"deny\""));
}
