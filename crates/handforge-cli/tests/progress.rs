//! The status dashboard, `stats`, `quiz` and `export` (learning-progress
//! spec), plus the offline weekly loop (content-distribution spec).

mod common;

use std::fs;
use std::path::Path;

use common::githttp::GitServer;
use common::{Env, toy_program};
use serde_json::json;

const NOW: &str = "2027-01-02T11:00:00Z";

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn both(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn status(e: &Env, now: &str) -> String {
    let out = e.cmd(now).arg("status").output().unwrap();
    assert!(out.status.success(), "{}", both(&out));
    stdout(&out)
}

/// A completion with a repository and commit, as `complete` records it.
fn complete_as(e: &Env, ts: &str, id: &str, ai_use: &str) {
    e.append_event(
        ts,
        json!({
            "type": "challenge_completed",
            "challenge": id,
            "ai_use": ai_use,
            "pledge": ai_use != "generated-code",
            "repo_url": format!("https://example.com/alice/{id}.git"),
            "commit": format!("{:0<40}", id.len()),
        }),
    );
}

/// Replaces the workspace path and evaluated commits in dashboard output.
fn redact(text: &str, e: &Env, srv: Option<&GitServer>) -> String {
    let mut t = text.replace(&e.ws.display().to_string(), "<ws>");
    if let Some(srv) = srv {
        t = t.replace(&srv.base, "<git>");
    }
    for ev in e.events_of("evaluation_recorded") {
        let sha = ev["commit"].as_str().unwrap();
        t = t.replace(&sha[..7], "<sha>");
    }
    t
}

#[test]
fn typical_week() {
    // alpha: m1 of 2 passed locally and verified, one hint, a linked
    // repository and an `incomplete` evaluation.
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let dir = e.ws.join("challenges/01-alpha");
    fs::write(dir.join("main.sh"), toy_program(false)).unwrap();
    e.git(&dir, &["add", "-A"]);
    e.git(&dir, &["commit", "-qm", "m1"]);
    e.cmd_at(NOW, &dir).arg("check").assert().success();
    e.cmd_at(NOW, &dir)
        .args(["hint", "--yes"])
        .assert()
        .success();
    let srv = GitServer::start();
    let url = srv.create("alice/alpha.git");
    e.cmd_at(NOW, &dir)
        .args(["repo", "link", &url])
        .assert()
        .success();
    e.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    e.cmd_at(NOW, &dir).arg("submit").assert().code(1);

    let text = redact(&status(&e, "2027-01-03T09:00:00Z"), &e, Some(&srv));
    insta::assert_snapshot!("typical_week", text);

    let st = e.status_json("2027-01-03T09:00:00Z");
    let a = &st["active"][0];
    assert_eq!(a["milestones"], json!({"passed": 1, "total": 2}));
    assert_eq!(a["hints_used"], 1);
    assert_eq!(a["repo"]["url"], url.as_str());
    assert_eq!(a["latest_evaluation"]["verdict"], "incomplete");
    assert_eq!(st["quiz"]["due"], 0);
    assert_eq!(st["streak"], json!({"current": 0, "longest": 0}));
    assert_eq!(st["next_release"]["state"], "scheduled");
    assert!(st["warnings"].as_array().unwrap().is_empty(), "{st}");
}

#[test]
fn no_repository_linked() {
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let text = redact(&status(&e, NOW), &e, None);
    insta::assert_snapshot!("no_repository_linked", text);
    let st = e.status_json(NOW);
    assert!(
        st["warnings"][0]
            .as_str()
            .unwrap()
            .contains("cannot be submitted until a public repository is linked"),
        "{st}"
    );
}

#[test]
fn buffer_running_low() {
    // Track: alpha, beta, kv-proto, kv-persist, gamma (ready), delta
    // (planned). With beta unlocked, three ready challenges remain ahead;
    // with kv-proto unlocked, only two.
    let e = Env::new();
    e.init(&["--max-active", "4"]);
    assert!(!status(&e, "2027-01-11T10:00:00Z").contains("fewer than three"));
    let text = redact(&status(&e, "2027-01-18T10:00:00Z"), &e, None);
    insta::assert_snapshot!("buffer_running_low", text);
    assert!(
        text.contains("fewer than three ready challenges remain after `kv-proto`"),
        "{text}"
    );
    assert!(text.contains("handforge update"), "{text}");
}

#[test]
fn track_complete() {
    let e = Env::new();
    let track = e.content.join("track.toml");
    let text = fs::read_to_string(&track).unwrap();
    let start = text.find("challenges = [").unwrap();
    fs::write(
        &track,
        format!("{}challenges = [\"alpha\", \"beta\"]\n", &text[..start]),
    )
    .unwrap();
    e.init(&[]);
    complete_as(&e, "2027-01-04T10:00:00Z", "alpha", "none");
    status(&e, "2027-01-11T10:00:00Z");
    e.cmd("2027-01-12T10:00:00Z")
        .args(["skip", "beta", "--yes"])
        .assert()
        .success();
    let text = redact(&status(&e, "2027-01-13T10:00:00Z"), &e, None);
    insta::assert_snapshot!("track_complete", text);
    let st = e.status_json("2027-01-13T10:00:00Z");
    assert_eq!(st["track_complete"], json!({"completed": 1, "skipped": 1}));
}

/// Drives releases weekly and completes challenges on the given days.
fn four_completions(e: &Env) {
    e.init(&["--max-active", "4"]);
    // Unlocks: alpha 01-02, beta 01-11, kv-proto 01-18, kv-persist 01-25.
    complete_as(e, "2027-01-05T10:00:00Z", "alpha", "none");
    status(e, "2027-01-11T10:00:00Z");
    complete_as(e, "2027-01-12T10:00:00Z", "beta", "none");
    status(e, "2027-01-18T10:00:00Z");
    complete_as(e, "2027-01-20T10:00:00Z", "kv-proto", "none");
    status(e, "2027-01-25T10:00:00Z");
    // A week without a completion, then kv-persist 11 days after unlock.
    status(e, "2027-02-01T10:00:00Z");
    complete_as(e, "2027-02-05T10:00:00Z", "kv-persist", "none");
}

fn stats_json(e: &Env, now: &str) -> serde_json::Value {
    let out = e.cmd(now).args(["stats", "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", both(&out));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn on_time_rate_and_a_broken_streak() {
    let e = Env::new();
    four_completions(&e);
    let now = "2027-02-06T10:00:00Z";
    let st = stats_json(&e, now);
    assert_eq!(st["completed"], 4);
    assert_eq!(st["on_time"], 3);
    assert_eq!(st["on_time_rate"], 0.75);
    // Three weeks in a row, then the week of 01-25 had no completion.
    assert_eq!(st["streak"], json!({"current": 1, "longest": 3}));
    assert_eq!(st["hand_written"], 4);
    assert_eq!(st["verifiable"], 4);
    assert_eq!(st["difficulty_over_time"].as_array().unwrap().len(), 4);
    let out = e.cmd(now).arg("stats").output().unwrap();
    let text = stdout(&out);
    assert!(text.contains("on time         75% (3 of 4"), "{text}");
    assert!(text.contains("weekly streak   1 (longest 3)"), "{text}");
    assert!(text.contains("topic coverage"), "{text}");
    assert!(text.contains("system-design"), "{text}");
}

#[test]
fn streak_kept_across_a_pause() {
    let e = Env::new();
    e.init(&["--max-active", "4"]);
    complete_as(&e, "2027-01-05T10:00:00Z", "alpha", "none");
    status(&e, "2027-01-11T10:00:00Z");
    // kv-proto early, so a challenge stays active through the pause.
    e.cmd("2027-01-11T11:00:00Z")
        .args(["next", "--early", "--yes"])
        .assert()
        .success();
    complete_as(&e, "2027-01-12T10:00:00Z", "beta", "none");
    // Two weeks of pause: the weeks of 01-18 and 01-25 neither count nor
    // break the streak, although kv-proto is active.
    e.cmd("2027-01-13T10:00:00Z")
        .args(["pause", "--weeks", "2"])
        .assert()
        .success();
    for t in [
        "2027-01-18T10:00:00Z",
        "2027-01-25T10:00:00Z",
        "2027-02-01T10:00:00Z",
    ] {
        status(&e, t);
    }
    assert_eq!(
        stats_json(&e, "2027-02-01T11:00:00Z")["streak"]["current"],
        2
    );
    complete_as(&e, "2027-02-02T10:00:00Z", "kv-proto", "none");
    assert_eq!(
        stats_json(&e, "2027-02-03T10:00:00Z")["streak"],
        json!({"current": 3, "longest": 3})
    );
}

#[test]
fn honest_generated_code_report_in_stats() {
    let e = Env::new();
    e.init(&["--max-active", "4"]);
    complete_as(&e, "2027-01-05T10:00:00Z", "alpha", "none");
    status(&e, "2027-01-11T10:00:00Z");
    complete_as(&e, "2027-01-12T10:00:00Z", "beta", "generated-code");
    let st = stats_json(&e, "2027-01-13T10:00:00Z");
    assert_eq!(st["completed"], 2);
    assert_eq!(st["hand_written"], 1);
    assert_eq!(st["generated_code"], 1);
    assert_eq!(st["hand_written_streak"], 0);
}

#[test]
fn unverifiable_completions_are_counted() {
    let e = Env::new();
    e.init(&[]);
    // A completion without a recorded repository cannot be re-verified.
    e.complete("2027-01-05T10:00:00Z", "alpha");
    let st = stats_json(&e, "2027-01-06T10:00:00Z");
    assert_eq!(st["verifiable"], 0);
    assert_eq!(st["unverifiable"], 1);
}

/// alpha completed on 01-03 with a one-question review.
fn quiz_env() -> Env {
    let e = Env::new();
    fs::write(
        e.content.join("challenges/alpha/review.md"),
        "# Review\n\n### Q1: Why?\n\nThink about it.\n\n**Answer:** Because.\n",
    )
    .unwrap();
    e.init(&[]);
    complete_as(&e, "2027-01-03T10:00:00Z", "alpha", "none");
    e
}

fn quiz(e: &Env, now: &str, input: &str) -> String {
    let out = e.cmd(now).arg("quiz").write_stdin(input).output().unwrap();
    assert!(out.status.success(), "{}", both(&out));
    stdout(&out)
}

#[test]
fn quiz_remembered_forgotten_and_nothing_due() {
    let e = quiz_env();
    // Nothing is due before the first day has passed.
    let text = quiz(&e, "2027-01-03T12:00:00Z", "");
    assert!(
        text.contains("no quiz questions are due; the next question is due Mon 2027-01-04 10:00"),
        "{text}"
    );
    // Day 1: the question shows, the answer is revealed on Enter.
    let text = quiz(&e, "2027-01-04T11:00:00Z", "\ny\n");
    assert!(text.contains("1 question due"), "{text}");
    assert!(text.contains("Q1 · 1-day box"), "{text}");
    assert!(text.contains("Why?\n\nThink about it."), "{text}");
    assert!(text.contains("Because."), "{text}");
    assert!(
        text.contains("remembered → 3-day box, due again Thu 2027-01-07 11:00"),
        "{text}"
    );
    // Scenario: Remembered answer — from the 3-day box to the 7-day box.
    let text = quiz(&e, "2027-01-07T11:00:00Z", "\ny\n");
    assert!(text.contains("Q1 · 3-day box"), "{text}");
    assert!(
        text.contains("remembered → 7-day box, due again Thu 2027-01-14 11:00"),
        "{text}"
    );
    // Scenario: Nothing due.
    let text = quiz(&e, "2027-01-10T11:00:00Z", "");
    assert!(
        text.contains("no quiz questions are due; the next question is due Thu 2027-01-14 11:00"),
        "{text}"
    );
    assert!(
        status(&e, "2027-01-10T11:00:00Z")
            .contains("QUIZ     none due · next Thu 2027-01-14 11:00")
    );
    assert!(status(&e, "2027-01-14T11:00:00Z").contains("QUIZ     1 question due"));
    let text = quiz(&e, "2027-01-14T11:00:00Z", "\ny\n");
    assert!(text.contains("remembered → 14-day box"), "{text}");
    // Scenario: Forgotten answer — from the 14-day box back to the 1-day box.
    let text = quiz(&e, "2027-01-28T11:00:00Z", "\nn\n");
    assert!(text.contains("Q1 · 14-day box"), "{text}");
    assert!(
        text.contains("forgotten → 1-day box, due again Fri 2027-01-29 11:00"),
        "{text}"
    );
    let grades: Vec<bool> = e
        .events_of("quiz_graded")
        .iter()
        .map(|g| g["remembered"].as_bool().unwrap())
        .collect();
    assert_eq!(grades, vec![true, true, true, false]);
}

#[test]
fn quiz_stops_without_grading() {
    let e = quiz_env();
    let text = quiz(&e, "2027-01-04T11:00:00Z", "q\n");
    assert!(!text.contains("Because."), "{text}");
    assert!(text.contains("graded 0; 1 still due"), "{text}");
    // End of input before grading records nothing either.
    quiz(&e, "2027-01-04T11:00:00Z", "\n");
    assert!(e.events_of("quiz_graded").is_empty());
}

#[test]
fn quiz_before_any_completion() {
    let e = Env::new();
    e.init(&[]);
    let text = quiz(&e, NOW, "");
    assert!(text.contains("no quiz questions yet"), "{text}");
}

/// The structure of a JSON value: object keys with the shape of their
/// values, the shape of an array's first element, and scalar types.
fn shape(v: &serde_json::Value, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                let kind = match v {
                    serde_json::Value::Object(_) => "object".to_string(),
                    serde_json::Value::Array(a) if a.is_empty() => "array (empty)".to_string(),
                    serde_json::Value::Array(_) => "array of".to_string(),
                    other => scalar(other).to_string(),
                };
                out.push_str(&format!("{pad}{k}: {kind}\n"));
                match v {
                    serde_json::Value::Object(_) => shape(v, indent + 1, out),
                    serde_json::Value::Array(a) if !a.is_empty() => shape(&a[0], indent + 1, out),
                    _ => {}
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", scalar(other))),
    }
}

fn scalar(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[test]
fn export() {
    let e = Env::new();
    e.init(&["--max-active", "4"]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let dir = e.ws.join("challenges/01-alpha");
    fs::write(dir.join("main.sh"), toy_program(true)).unwrap();
    e.git(&dir, &["add", "-A"]);
    e.git(&dir, &["commit", "-qm", "my work"]);
    e.cmd_at(NOW, &dir)
        .args(["hint", "--yes"])
        .assert()
        .success();
    let srv = GitServer::start();
    let url = srv.create("alice/alpha.git");
    e.cmd_at(NOW, &dir)
        .args(["repo", "link", &url])
        .assert()
        .success();
    e.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let t = "2027-01-05T10:00:00Z";
    e.cmd_at(t, &dir).arg("submit").assert().success();
    e.cmd_at(t, &dir)
        .args([
            "complete",
            "--ai-use",
            "none",
            "--hand-written",
            "--no-retro",
        ])
        .assert()
        .success();
    let sha = e.git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
    status(&e, "2027-01-11T10:00:00Z");
    e.cmd("2027-01-12T10:00:00Z")
        .args(["quiz"])
        .write_stdin("\ny\n")
        .assert()
        .success();
    let out = e
        .cmd("2027-01-12T10:00:00Z")
        .args(["export", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["schema_version"], 1);
    let ids: Vec<&str> = doc["challenges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["alpha", "beta"]);
    let alpha = &doc["challenges"][0];
    assert_eq!(alpha["status"], "completed");
    assert_eq!(alpha["completed"]["repo_url"], url.as_str());
    assert_eq!(alpha["completed"]["commit"], sha.as_str());
    assert_eq!(alpha["evaluations"][0]["commit"], sha.as_str());
    assert_eq!(alpha["repo"]["url"], url.as_str());
    assert_eq!(alpha["hints_used"], 1);
    assert_eq!(doc["challenges"][1]["status"], "unlocked");
    assert_eq!(doc["quiz"]["grades"].as_array().unwrap().len(), 1);
    assert_eq!(doc["stats"]["completed"], 1);

    let mut s = String::new();
    shape(&doc, 0, &mut s);
    insta::assert_snapshot!("export_shape", s);
}

#[test]
fn offline_weekly_loop() {
    // Content-distribution: every weekly-loop command works without network
    // access; `submit` explains that it needs the network.
    if !Env::can_unshare() {
        eprintln!("skipped: unshare --net --map-root-user is not available");
        return;
    }
    let e = Env::new();
    e.init(&[]);
    let dir = e.ws.join("challenges/01-alpha");
    let offline = |now: &str, cwd: &Path, args: &[&str]| {
        let out = e.offline_at(now, cwd).args(args).output().unwrap();
        assert!(out.status.success(), "offline {args:?}: {}", both(&out));
        stdout(&out)
    };
    offline(NOW, &e.ws, &["status"]);
    offline(NOW, &e.ws, &["open", "--viewer", "terminal"]);
    offline(NOW, &e.ws, &["start", "alpha"]);
    fs::write(dir.join("main.sh"), toy_program(true)).unwrap();
    e.git(&dir, &["add", "-A"]);
    e.git(&dir, &["commit", "-qm", "my work"]);
    offline(NOW, &dir, &["hint", "--yes"]);
    offline(NOW, &dir, &["check", "--all"]);

    // beta's benchmark serves on loopback, which stays up offline.
    let t = "2027-01-11T10:00:00Z";
    offline(t, &e.ws, &["start", "beta"]);
    let beta = e.ws.join("challenges/02-beta");
    fs::write(beta.join("main.sh"), toy_program(true)).unwrap();
    offline(t, &beta, &["bench"]);

    // Online: link, push and submit alpha.
    let srv = GitServer::start();
    let url = srv.create("alice/alpha.git");
    e.cmd_at(t, &dir)
        .args(["repo", "link", &url])
        .assert()
        .success();
    e.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    e.cmd_at(t, &dir).arg("submit").assert().success();

    // Offline again: submit refuses and records nothing.
    let out = e.offline_at(t, &dir).arg("submit").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(
        both(&out).contains("evaluation needs to fetch the public repository"),
        "{}",
        both(&out)
    );
    assert_eq!(e.events_of("evaluation_recorded").len(), 1);

    offline(
        t,
        &dir,
        &[
            "complete",
            "--ai-use",
            "none",
            "--hand-written",
            "--no-retro",
        ],
    );
    let text = offline("2027-01-12T11:00:00Z", &e.ws, &["quiz"]);
    assert!(text.contains("question"), "{text}");
    offline("2027-01-12T11:00:00Z", &e.ws, &["stats"]);
}
