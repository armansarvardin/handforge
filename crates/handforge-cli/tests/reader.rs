//! `handforge open`, `hint` and `roadmap` (challenge-reader spec).

mod common;

use std::fs;

use common::Env;
use predicates::prelude::*;

const NOW: &str = "2027-01-02T11:00:00Z";

fn ready() -> Env {
    let e = Env::new();
    e.init(&[]);
    e
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

// ---- open ----------------------------------------------------------------

#[test]
fn default_open_shows_the_oldest_active_brief_in_the_terminal() {
    // Scenario: Default open. Also: Figure in the terminal.
    let e = ready();
    let out = e.cmd(NOW).arg("open").output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Brief v1 of alpha"), "{text}");
    let svg = e.content.join("challenges/alpha/diagrams/arch.svg");
    assert!(text.contains("Arch"), "{text}");
    assert!(text.contains(&svg.display().to_string()), "{text}");
    assert!(!text.contains('\u{1b}'), "NO_COLOR output has escape codes");
    assert!(e.opened().is_empty());
}

#[test]
fn open_inside_a_challenge_uses_that_challenge() {
    let e = ready();
    e.cmd(NOW)
        .args(["next", "--early", "--yes"])
        .assert()
        .success();
    e.cmd(NOW).args(["start", "beta"]).assert().success();
    let dir = e.ws.join("challenges/02-beta");
    e.cmd_at(NOW, &dir)
        .args(["open", "guide"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Guide v1 of beta"));
}

#[test]
fn viewer_override_opens_the_prebuilt_pdf() {
    // Scenario: Viewer override. Also: PDF from the bundle.
    let e = ready();
    let pdf = e.content.join("challenges/alpha/guide.pdf");
    fs::write(&pdf, "%PDF-1.7\n").unwrap();
    e.cmd(NOW)
        .args(["open", "guide", "--viewer", "pdf"])
        .assert()
        .success();
    assert_eq!(e.opened(), vec![pdf]);
}

#[test]
fn pdf_missing_without_toolchain_suggests_html() {
    // Scenario: PDF missing.
    let e = ready();
    let empty = e.home.join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let out = e
        .cmd(NOW)
        .env("PATH", &empty)
        .args(["open", "brief", "--viewer", "pdf"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("PDF"), "{err}");
    assert!(err.contains("typst"), "{err}");
    assert!(err.contains("--viewer html"), "{err}");
    assert!(e.opened().is_empty());
}

#[test]
fn html_viewer_writes_a_self_contained_page() {
    // Scenario: Offline HTML.
    let e = ready();
    e.cmd(NOW)
        .args(["open", "--viewer", "html"])
        .assert()
        .success();
    let opened = e.opened();
    assert_eq!(
        opened,
        vec![e.ws.join(".handforge/cache/html/alpha-brief.html")]
    );
    let html = fs::read_to_string(&opened[0]).unwrap();
    assert!(html.contains("Brief v1 of alpha"));
    assert!(html.contains("<svg"), "diagram not inlined");
    for remote in [
        "src=\"http",
        "href=\"http",
        "src=\"//",
        "href=\"//",
        "@import",
    ] {
        assert!(!html.contains(remote), "remote reference {remote}");
    }
}

#[test]
fn configured_html_viewer_is_the_default() {
    let e = Env::new();
    e.init(&["--viewer", "html"]);
    e.cmd(NOW).args(["open", "guide"]).assert().success();
    assert_eq!(
        e.opened(),
        vec![e.ws.join(".handforge/cache/html/alpha-guide.html")]
    );
}

#[test]
fn markdown_viewer_opens_the_source_in_the_editor() {
    let e = ready();
    e.cmd(NOW)
        .args(["open", "guide", "--viewer", "markdown"])
        .assert()
        .success();
    assert_eq!(
        e.opened(),
        vec![e.content.join("challenges/alpha/guide.md")]
    );
    // Once started, the challenge's own copy in docs/ opens.
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    e.cmd(NOW)
        .args(["open", "guide", "--viewer", "markdown"])
        .assert()
        .success();
    assert_eq!(
        e.opened()[1],
        e.ws.join("challenges/01-alpha/docs/guide.md")
    );
}

#[test]
fn opening_a_locked_challenge_is_refused_with_its_date() {
    // Scenario: Opening a locked challenge.
    let e = ready();
    for viewer in ["terminal", "html", "pdf", "markdown"] {
        let out = e
            .cmd(NOW)
            .args(["open", "--challenge", "beta", "--viewer", viewer])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{viewer}");
        assert!(stdout(&out).is_empty(), "{viewer}: {}", stdout(&out));
        let err = stderr(&out);
        assert!(err.contains("locked"), "{err}");
        // The first slot is the earliest one at least five days after init.
        assert!(err.contains("Mon 2027-01-11"), "{err}");
        assert!(!err.contains("Brief v1"), "{err}");
    }
    assert!(e.opened().is_empty());
}

#[test]
fn unknown_challenge_is_a_usage_error() {
    let e = ready();
    e.cmd(NOW)
        .args(["open", "--challenge", "nope"])
        .assert()
        .code(2);
}

#[test]
fn review_shows_questions_before_completion_and_answers_after() {
    // Scenario: Review before completion.
    let e = ready();
    let out = e.cmd(NOW).args(["open", "review"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Question one?") && text.contains("Question two?"),
        "{text}"
    );
    assert!(text.contains("answers unlock when you complete"), "{text}");
    assert!(
        !text.contains("Answer one") && !text.contains("Answer two"),
        "{text}"
    );

    // The editor gets a questions-only copy, never the source.
    e.cmd(NOW)
        .args(["open", "review", "--viewer", "markdown"])
        .assert()
        .success();
    let copy = e.opened()[0].clone();
    assert_eq!(copy, e.ws.join(".handforge/cache/md/alpha-review.md"));
    assert!(!fs::read_to_string(&copy).unwrap().contains("Answer one"));

    // HTML is gated too.
    e.cmd(NOW)
        .args(["open", "review", "--viewer", "html"])
        .assert()
        .success();
    let html = fs::read_to_string(e.ws.join(".handforge/cache/html/alpha-review.html")).unwrap();
    assert!(html.contains("Question one?") && !html.contains("Answer one"));

    e.complete("2027-01-02T12:00:00Z", "alpha");
    let out = e
        .cmd("2027-01-02T13:00:00Z")
        .args(["open", "review", "--challenge", "alpha"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Answer one") && text.contains("Answer two"),
        "{text}"
    );
    assert!(!text.contains("answers unlock"), "{text}");
}

#[test]
fn review_has_no_pdf() {
    let e = ready();
    e.cmd(NOW)
        .args(["open", "review", "--viewer", "pdf"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--viewer html"));
}

// ---- hint ----------------------------------------------------------------

#[test]
fn first_hint_is_shown_and_recorded() {
    // Scenario: First hint.
    let e = ready();
    let out = e
        .cmd(NOW)
        .args(["hint", "--milestone", "m2", "--yes"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Hint 1 of 1"), "{text}");
    assert!(text.contains("Hint one of m2 for alpha."), "{text}");
    let events = e.events_of("hint_revealed");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["challenge"], "alpha");
    assert_eq!(events[0]["milestone"], "m2");
    assert_eq!(events[0]["hint"], 1);
}

#[test]
fn hints_are_revealed_progressively_for_the_current_milestone() {
    let e = ready();
    let out = e.cmd(NOW).args(["hint", "--yes"]).output().unwrap();
    let text = stdout(&out);
    assert!(text.contains("Hint one of m1 for alpha."), "{text}");
    assert!(!text.contains("Hint two"), "{text}");
    assert!(text.contains("1 more hint(s)"), "{text}");
    let out = e.cmd(NOW).args(["hint", "--yes"]).output().unwrap();
    let text = stdout(&out);
    assert!(
        text.contains("Hint 2 of 2") && text.contains("Hint two of m1"),
        "{text}"
    );
    assert!(!text.contains("Hint one of m1"), "{text}");
    let hints: Vec<u64> = e
        .events_of("hint_revealed")
        .iter()
        .map(|h| h["hint"].as_u64().unwrap())
        .collect();
    assert_eq!(hints, vec![1, 2]);
}

#[test]
fn no_more_hints_points_to_the_pitfalls_and_records_nothing() {
    // Scenario: No more hints.
    let e = ready();
    e.cmd(NOW)
        .args(["hint", "--milestone", "m2", "--yes"])
        .assert()
        .success();
    let out = e
        .cmd(NOW)
        .args(["hint", "--milestone", "m2", "--yes"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("no hints remain for milestone `m2`"),
        "{text}"
    );
    assert!(text.contains("Pitfalls"), "{text}");
    // The second Pitfalls heading of the guide (milestone 2) has the anchor `pitfalls-1`.
    assert!(text.contains("guide.md#pitfalls-1"), "{text}");
    assert!(!text.contains("Hint one of m2"), "{text}");
    assert_eq!(e.events_of("hint_revealed").len(), 1);
}

#[test]
fn hint_needs_confirmation() {
    let e = ready();
    let out = e.cmd(NOW).arg("hint").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("--yes"));
    assert!(!stdout(&out).contains("Hint one"));
    assert!(e.events_of("hint_revealed").is_empty());
}

#[test]
fn hint_list_shows_only_revealed_hints() {
    let e = ready();
    e.cmd(NOW)
        .args(["hint", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("no hints revealed yet"));
    e.cmd(NOW).args(["hint", "--yes"]).assert().success();
    let out = e.cmd(NOW).args(["hint", "--list"]).output().unwrap();
    let text = stdout(&out);
    assert!(text.contains("Hint one of m1"), "{text}");
    assert!(
        !text.contains("Hint two of m1") && !text.contains("m2 for"),
        "{text}"
    );
    assert_eq!(e.events_of("hint_revealed").len(), 1);
}

#[test]
fn hints_of_locked_challenges_and_unknown_milestones_are_refused() {
    let e = ready();
    let out = e
        .cmd(NOW)
        .args(["hint", "--challenge", "beta", "--yes"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("locked"));
    assert!(!stdout(&out).contains("Hint"));
    e.cmd(NOW)
        .args(["hint", "--milestone", "m9", "--yes"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("m1, m2"));
    assert!(e.events_of("hint_revealed").is_empty());
}

// ---- roadmap -------------------------------------------------------------

fn roadmap(e: &Env, now: &str) -> serde_json::Value {
    let out = e.cmd(now).args(["roadmap", "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn rows(r: &serde_json::Value) -> Vec<serde_json::Value> {
    r["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["challenges"].as_array().unwrap().clone())
        .collect()
}

fn row(r: &serde_json::Value, id: &str) -> serde_json::Value {
    rows(r).into_iter().find(|c| c["id"] == id).unwrap()
}

#[test]
fn projected_dates_follow_the_weekly_slots() {
    // Scenario: Projected dates.
    let e = Env::new();
    // Initialized on a Tuesday, so Monday 2027-01-04 is the first slot (at
    // least five days after init).
    let ws = e.ws.display().to_string();
    e.cmd("2026-12-29T10:00:00Z")
        .args([
            "init",
            &ws,
            "--yes",
            "--timezone",
            "UTC",
            "--max-active",
            "2",
            "--release-day",
            "mon",
            "--release-time",
            "09:00",
        ])
        .assert()
        .success();
    let r = roadmap(&e, NOW);
    assert_eq!(row(&r, "alpha")["status"], "active");
    assert!(row(&r, "alpha")["projected_at"].is_null());
    for (id, at) in [
        ("beta", "2027-01-04T09:00:00Z"),
        ("kv-proto", "2027-01-11T09:00:00Z"),
        ("kv-persist", "2027-01-18T09:00:00Z"),
    ] {
        assert_eq!(row(&r, id)["status"], "upcoming", "{id}");
        assert_eq!(row(&r, id)["projected_at"], at, "{id}");
    }
    let out = e.cmd(NOW).arg("roadmap").output().unwrap();
    let text = stdout(&out);
    assert!(text.contains("Tier one"), "{text}");
    assert!(text.contains("projected Mon 2027-01-04 09:00"), "{text}");
    assert!(text.contains("projected Mon 2027-01-18 09:00"), "{text}");
}

#[test]
fn roadmap_lists_every_status() {
    let e = Env::new();
    e.init(&["--max-active", "1"]);
    // A ready challenge inserted before the learner's position is a bonus.
    let from = e.content.join("challenges/alpha");
    let to = e.content.join("challenges/zeta");
    fs::create_dir_all(to.join("diagrams")).unwrap();
    fs::copy(from.join("brief.md"), to.join("brief.md")).unwrap();
    let manifest = fs::read_to_string(from.join("challenge.toml"))
        .unwrap()
        .replace("id = \"alpha\"", "id = \"zeta\"")
        .replace("Build alpha", "Build zeta");
    fs::write(to.join("challenge.toml"), manifest).unwrap();
    let track = fs::read_to_string(e.content.join("track.toml"))
        .unwrap()
        .replace("[\"alpha\"", "[\"zeta\", \"alpha\"");
    fs::write(e.content.join("track.toml"), track).unwrap();

    e.cmd(NOW)
        .args(["skip", "alpha", "--yes"])
        .assert()
        .success();
    // Slot 1 (2027-01-11) unlocks beta, which is then completed; slot 2
    // unlocks kv-proto; slot 3 holds kv-persist at the limit of one.
    e.cmd("2027-01-11T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    e.complete("2027-01-11T11:00:00Z", "beta");
    e.cmd("2027-01-18T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    let later = "2027-01-25T10:00:00Z";
    let r = roadmap(&e, later);
    let statuses: Vec<(String, String)> = rows(&r)
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expect = [
        ("zeta", "bonus"),
        ("alpha", "skipped"),
        ("beta", "completed"),
        ("kv-proto", "active"),
        ("kv-persist", "held"),
        ("gamma", "upcoming"),
        ("delta", "planned"),
    ];
    let expect: Vec<(String, String)> = expect
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    assert_eq!(statuses, expect);
    let gamma = row(&r, "gamma");
    assert_eq!(gamma["title"], "Build gamma");
    assert_eq!(gamma["topics"], serde_json::json!(["misc/topic"]));
    assert_eq!(gamma["real_world_system"], "X");
    assert!(gamma["projected_at"].is_string());
    assert_eq!(r["track"], "systems");
    let text = stdout(&e.cmd(later).arg("roadmap").output().unwrap());
    assert!(text.contains("held: unlocks when you finish"), "{text}");
    assert!(text.contains("handforge next --bonus zeta"), "{text}");
}
