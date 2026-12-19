//! `tick`, release notifications, the systemd timer, GitHub release issues,
//! the daily auto-update and `report` (release-notifications spec, plus the
//! auto-update and report parts of content-distribution and content-pipeline).

mod common;

use std::fs;
use std::path::PathBuf;

use common::Env;
use common::http::{Server, dead_url};
use serde_json::json;

const NOW: &str = "2027-01-02T11:00:00Z";

fn both(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Replaces `from` with `to` in handforge.toml.
fn set_config(e: &Env, from: &str, to: &str) {
    let p = e.ws.join("handforge.toml");
    let text = fs::read_to_string(&p).unwrap();
    assert!(text.contains(from), "{from} not in:\n{text}");
    fs::write(p, text.replacen(from, to, 1)).unwrap();
}

fn notifications_file(e: &Env) -> PathBuf {
    e.home.join("notifications.jsonl")
}

/// Every notification sent so far, as `(title, body)`.
fn notifications(e: &Env) -> Vec<(String, String)> {
    fs::read_to_string(notifications_file(e))
        .unwrap_or_default()
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            (
                v["title"].as_str().unwrap().to_string(),
                v["body"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn titles(e: &Env) -> Vec<String> {
    notifications(e).into_iter().map(|(t, _)| t).collect()
}

fn tick(e: &Env, now: &str) -> std::process::Output {
    let notifier = format!("file:{}", notifications_file(e).display());
    let out = e
        .cmd(now)
        .env("HANDFORGE_NOTIFIER", notifier)
        .arg("tick")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    out
}

fn tick_log(e: &Env) -> String {
    fs::read_to_string(e.ws.join(".handforge/logs/tick.log")).unwrap_or_default()
}

#[test]
fn tick_runs_twice() {
    let e = Env::new();
    e.init(&[]);
    tick(&e, NOW);
    assert_eq!(titles(&e), vec!["Week 1: Build alpha"]);
    let (_, body) = &notifications(&e)[0];
    assert!(body.contains("Difficulty 1/5"), "{body}");
    assert!(body.contains("real-world system: X"), "{body}");
    assert!(body.contains("handforge open alpha"), "{body}");
    // An hour later: nothing new.
    tick(&e, "2027-01-02T12:00:00Z");
    assert_eq!(titles(&e).len(), 1);
    let sent = e.events_of("notification_sent");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["ref"], "unlock:alpha");
    assert!(e.ws.join(".handforge/cache/last-tick").is_file());
}

#[test]
fn unlock_happened_during_another_command() {
    let e = Env::new();
    e.init(&[]);
    tick(&e, NOW);
    // `status` processes the Monday slot and unlocks beta.
    e.cmd("2027-01-11T09:30:00Z")
        .arg("status")
        .assert()
        .success();
    assert!(
        e.active_ids("2027-01-11T09:30:00Z")
            .contains(&"beta".to_string())
    );
    tick(&e, "2027-01-11T10:00:00Z");
    tick(&e, "2027-01-11T11:00:00Z");
    assert_eq!(
        titles(&e),
        vec!["Week 1: Build alpha", "Week 2: Build beta"]
    );
}

#[test]
fn release_held_at_the_limit() {
    let e = Env::new();
    e.init(&[]);
    tick(&e, "2027-01-11T10:00:00Z");
    // alpha and beta are active; the slot of 01-18 is held for kv-proto.
    tick(&e, "2027-01-18T10:00:00Z");
    tick(&e, "2027-01-18T11:00:00Z");
    tick(&e, "2027-01-19T11:00:00Z");
    let held: Vec<(String, String)> = notifications(&e)
        .into_iter()
        .filter(|(t, _)| t.contains("waiting"))
        .collect();
    assert_eq!(held.len(), 1, "{:?}", notifications(&e));
    assert!(
        held[0]
            .1
            .contains("Build kv-proto (`kv-proto`) unlocks as soon as you complete or skip")
    );
}

#[test]
fn release_held_because_content_is_not_ready() {
    let e = Env::new();
    let beta = e.content.join("challenges/beta/challenge.toml");
    let text = fs::read_to_string(&beta).unwrap();
    fs::write(
        &beta,
        text.replace("status = \"ready\"", "status = \"planned\""),
    )
    .unwrap();
    e.init(&[]);
    tick(&e, "2027-01-11T10:00:00Z");
    tick(&e, "2027-01-11T11:00:00Z");
    let not_ready: Vec<String> = titles(&e)
        .into_iter()
        .filter(|t| t.contains("not ready"))
        .collect();
    assert_eq!(not_ready.len(), 1, "{:?}", titles(&e));
}

#[test]
fn no_notification_service() {
    let e = Env::new();
    e.init(&[]);
    let out = e
        .cmd("2027-01-11T10:00:00Z")
        .env("HANDFORGE_NOTIFIER", "none")
        .arg("tick")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    // The release is recorded and logged; nothing is marked as sent.
    assert!(
        e.active_ids("2027-01-11T10:00:00Z")
            .contains(&"beta".to_string())
    );
    let log = tick_log(&e);
    assert!(
        log.contains("Week 2: Build beta (unlock:beta); not shown"),
        "{log}"
    );
    assert!(e.events_of("notification_sent").is_empty());
    // Once a service is back, the unlocks are announced once.
    tick(&e, "2027-01-11T11:00:00Z");
    assert_eq!(
        titles(&e),
        vec!["Week 1: Build alpha", "Week 2: Build beta"]
    );
}

#[test]
fn pause_end_is_announced_once() {
    let e = Env::new();
    e.init(&[]);
    tick(&e, NOW);
    e.cmd("2027-01-03T10:00:00Z")
        .args(["pause", "--weeks", "2"])
        .assert()
        .success();
    let until = e.events_of("paused")[0]["until"]
        .as_str()
        .unwrap()
        .to_string();
    let until: jiff::Timestamp = until.parse().unwrap();
    let after = until
        .checked_add(jiff::SignedDuration::from_hours(1))
        .unwrap();
    let later = until
        .checked_add(jiff::SignedDuration::from_hours(2))
        .unwrap();
    tick(&e, &after.to_string());
    tick(&e, &later.to_string());
    let over: Vec<String> = titles(&e)
        .into_iter()
        .filter(|t| t.contains("pause is over"))
        .collect();
    assert_eq!(over.len(), 1, "{:?}", titles(&e));
}

#[test]
fn desktop_notifications_off() {
    let e = Env::new();
    e.init(&[]);
    set_config(&e, "desktop = true", "desktop = false");
    tick(&e, NOW);
    assert!(titles(&e).is_empty());
    assert!(e.events_of("notification_sent").is_empty());
}

/// A fake `systemctl` that logs its arguments and answers `show`.
fn fake_systemctl(e: &Env) -> PathBuf {
    let path = e.home.join("bin/systemctl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$2\" = show ]; then\n  echo ActiveState=active\n  echo UnitFileState=enabled\n  echo 'NextElapseUSecRealtime=Sat 2027-01-02 12:00:00 UTC'\nfi\n",
            e.home.join("systemctl.log").display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn install_status_and_uninstall_the_timer() {
    let e = Env::new();
    e.init(&[]);
    let systemctl = fake_systemctl(&e);
    let run = |args: &[&str]| {
        let out = e
            .cmd(NOW)
            .env("HANDFORGE_SYSTEMCTL", &systemctl)
            .env("XDG_CONFIG_HOME", e.home.join(".config"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", both(&out));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let units = e.home.join(".config/systemd/user");
    let out = run(&["notify", "status"]);
    assert!(out.contains("not installed"), "{out}");

    run(&["notify", "install"]);
    let service = fs::read_to_string(units.join("handforge-tick.service")).unwrap();
    let timer = fs::read_to_string(units.join("handforge-tick.timer")).unwrap();
    assert!(
        service.contains(&format!("tick --workspace {}", e.ws.display())),
        "{service}"
    );
    assert!(
        timer.contains("OnCalendar=hourly\nPersistent=true"),
        "{timer}"
    );
    let log = fs::read_to_string(e.home.join("systemctl.log")).unwrap();
    assert!(
        log.contains("--user daemon-reload\n--user enable --now handforge-tick.timer"),
        "{log}"
    );

    tick(&e, NOW);
    let out = run(&["notify", "status"]);
    assert!(out.contains("installed · active · enabled"), "{out}");
    assert!(
        out.contains("next run   Sat 2027-01-02 12:00:00 UTC"),
        "{out}"
    );
    assert!(out.contains("last tick  Sat 2027-01-02 11:00"), "{out}");

    run(&["notify", "uninstall"]);
    assert!(!units.join("handforge-tick.timer").exists());
    assert!(!units.join("handforge-tick.service").exists());
    let log = fs::read_to_string(e.home.join("systemctl.log")).unwrap();
    assert!(
        log.contains("--user disable --now handforge-tick.timer"),
        "{log}"
    );
}

#[test]
fn notify_test_reports_each_channel() {
    let e = Env::new();
    e.init(&[]);
    let notifier = format!("file:{}", notifications_file(&e).display());
    let out = e
        .cmd(NOW)
        .env("HANDFORGE_NOTIFIER", &notifier)
        .args(["notify", "test"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    assert!(both(&out).contains("desktop: ok"), "{}", both(&out));
    assert_eq!(titles(&e).len(), 1);
    let out = e
        .cmd(NOW)
        .env("HANDFORGE_NOTIFIER", "none")
        .args(["notify", "test"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(both(&out).contains("desktop: failed"), "{}", both(&out));
}

/// A fake `gh` for issues: logs each call (and the stdin of
/// `--body-file -`) to `gh.log`, is logged in while `gh-authed` exists, and
/// numbers new issues from 7.
fn fake_gh(e: &Env) -> PathBuf {
    let path = e.home.join("bin/gh");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let home = e.home.display();
    fs::write(
        &path,
        format!(
            r#"#!/bin/sh
log='{home}/gh.log'
printf 'ARGS %s\n' "$*" >> "$log"
case " $* " in *" --body-file - "*) printf 'STDIN ' >> "$log"; cat >> "$log"; printf '\n' >> "$log" ;; esac
case "$1 $2" in
  "auth status") [ -e '{home}/gh-authed' ] && exit 0; echo "not logged in" >&2; exit 1 ;;
  "issue create")
    repo=; while [ $# -gt 0 ]; do [ "$1" = --repo ] && repo="$2"; shift; done
    n=$(cat '{home}/gh-next' 2>/dev/null || echo 7); echo $((n + 1)) > '{home}/gh-next'
    echo "https://github.com/$repo/issues/$n" ;;
  *) exit 0 ;;
esac
"#
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(e.home.join("gh-authed"), "").unwrap();
    path
}

fn gh_log(e: &Env) -> String {
    fs::read_to_string(e.home.join("gh.log")).unwrap_or_default()
}

fn tick_gh(e: &Env, now: &str, gh: &PathBuf) {
    let notifier = format!("file:{}", notifications_file(e).display());
    let out = e
        .cmd(now)
        .env("HANDFORGE_NOTIFIER", notifier)
        .env("HANDFORGE_GH", gh)
        .arg("tick")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
}

fn github_env() -> (Env, PathBuf) {
    let e = Env::new();
    e.init(&[]);
    set_config(
        &e,
        "github_issues = false",
        "github_issues = true\nissues_repo = \"alice/handforge-ws\"",
    );
    let gh = fake_gh(&e);
    (e, gh)
}

#[test]
fn issue_opened_on_unlock_and_closed_on_completion() {
    let (e, gh) = github_env();
    tick_gh(&e, NOW, &gh);
    let log = gh_log(&e);
    assert!(
        log.contains("ARGS label create handforge --repo alice/handforge-ws --force"),
        "{log}"
    );
    assert!(
        log.contains("ARGS issue create --repo alice/handforge-ws --title Week 1: Build alpha --body-file - --label handforge"),
        "{log}"
    );
    assert!(
        log.contains("- [ ] `m1` First\n- [ ] `m2` Second\n"),
        "{log}"
    );
    let opened = e.events_of("issue_opened");
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["number"], 7);
    assert_eq!(
        opened[0]["url"],
        "https://github.com/alice/handforge-ws/issues/7"
    );
    // Nothing is opened twice.
    tick_gh(&e, "2027-01-02T12:00:00Z", &gh);
    assert_eq!(gh_log(&e).matches("issue create").count(), 1);

    let sha = "3f2a9c1".repeat(5) + "abcde";
    e.append_event(
        "2027-01-08T10:00:00Z",
        json!({
            "type": "challenge_completed", "challenge": "alpha", "ai_use": "none", "pledge": true,
            "repo_url": "https://github.com/alice/handforge-alpha.git", "commit": sha,
        }),
    );
    tick_gh(&e, "2027-01-08T11:00:00Z", &gh);
    let log = gh_log(&e);
    assert!(
        log.contains(&format!(
            "ARGS issue close 7 --repo alice/handforge-ws --comment Completed on Fri 2027-01-08 10:00. Evaluated commit: https://github.com/alice/handforge-alpha/commit/{sha}. Retrospective: `journal/01-alpha.md`."
        )),
        "{log}"
    );
    assert_eq!(e.events_of("issue_closed").len(), 1);
}

#[test]
fn gh_not_authenticated() {
    let (e, gh) = github_env();
    fs::remove_file(e.home.join("gh-authed")).unwrap();
    tick_gh(&e, NOW, &gh);
    assert!(e.events_of("issue_opened").is_empty());
    assert!(tick_log(&e).contains("`gh auth login`"), "{}", tick_log(&e));
    // The unlock itself was recorded and announced.
    assert_eq!(titles(&e), vec!["Week 1: Build alpha"]);
    // Once gh is logged in, a later run opens the issue.
    fs::write(e.home.join("gh-authed"), "").unwrap();
    tick_gh(&e, "2027-01-02T12:00:00Z", &gh);
    assert_eq!(e.events_of("issue_opened").len(), 1);
}

#[test]
fn issues_repository_from_the_workspace_origin() {
    let e = Env::new();
    e.init(&[]);
    set_config(&e, "github_issues = false", "github_issues = true");
    e.git(
        &e.ws,
        &["remote", "add", "origin", "git@github.com:alice/my-ws.git"],
    );
    let gh = fake_gh(&e);
    tick_gh(&e, NOW, &gh);
    assert_eq!(e.events_of("issue_opened")[0]["repo"], "alice/my-ws");
}

/// Publishes the fixture as `version`, with beta `ready` or `planned`.
fn publish(e: &Env, srv: &Server, version: &str, beta_ready: bool) {
    let p = e.content.join("challenges/beta/challenge.toml");
    let text = fs::read_to_string(&p).unwrap();
    let text = if beta_ready {
        text.replace("status = \"planned\"", "status = \"ready\"")
    } else {
        text.replace("status = \"ready\"", "status = \"planned\"")
    };
    fs::write(&p, text).unwrap();
    srv.publish(&e.content, version, None, false);
}

fn tick_release(e: &Env, now: &str, api: &str) -> std::process::Output {
    let notifier = format!("file:{}", notifications_file(e).display());
    let out = e
        .cmd_release(now, api)
        .env("HANDFORGE_NOTIFIER", notifier)
        .arg("tick")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    out
}

fn init_release(e: &Env, srv: &Server) {
    let ws = e.ws.display().to_string();
    e.cmd_release("2027-01-02T10:00:00Z", &srv.base)
        .args(["init", &ws, "--yes", "--timezone", "UTC"])
        .assert()
        .success();
}

#[test]
fn new_content_arrives_before_the_release() {
    let e = Env::new();
    let srv = Server::start();
    publish(&e, &srv, "0.1.0", false);
    init_release(&e, &srv);
    // The pipeline publishes beta on Sunday; tick installs it that evening.
    publish(&e, &srv, "0.2.0", true);
    tick_release(&e, "2027-01-10T20:00:00Z", &srv.base);
    assert_eq!(e.current_content(), "0.2.0");
    assert!(
        tick_log(&e).contains("installed content 0.2.0 (was 0.1.0)"),
        "{}",
        tick_log(&e)
    );
    // Within 24 hours there is no second check.
    publish(&e, &srv, "0.3.0", true);
    tick_release(&e, "2027-01-11T10:00:00Z", &srv.base);
    assert_eq!(e.current_content(), "0.2.0");
    // Monday's slot releases beta, which is ready.
    assert!(
        titles(&e).contains(&"Week 2: Build beta".to_string()),
        "{:?}",
        titles(&e)
    );
    // A day later the next check runs.
    tick_release(&e, "2027-01-11T21:00:00Z", &srv.base);
    assert_eq!(e.current_content(), "0.3.0");
}

#[test]
fn offline_tick() {
    let e = Env::new();
    let srv = Server::start();
    publish(&e, &srv, "0.1.0", true);
    init_release(&e, &srv);
    tick_release(&e, "2027-01-03T10:00:00Z", &dead_url());
    assert_eq!(e.current_content(), "0.1.0");
    assert!(
        tick_log(&e).contains("content update check failed, keeping the installed content"),
        "{}",
        tick_log(&e)
    );
}

#[test]
fn auto_update_disabled() {
    let e = Env::new();
    let srv = Server::start();
    publish(&e, &srv, "0.1.0", true);
    init_release(&e, &srv);
    set_config(&e, "auto_update = true", "auto_update = false");
    publish(&e, &srv, "0.2.0", true);
    tick_release(&e, "2027-01-03T10:00:00Z", &srv.base);
    assert_eq!(e.current_content(), "0.1.0");
    assert!(!e.ws.join(".handforge/cache/update-check").exists());
    assert!(!tick_log(&e).contains("content"), "{}", tick_log(&e));
}

#[test]
fn learner_reports_a_wrong_check() {
    let e = Env::new();
    e.init(&[]);
    let gh = fake_gh(&e);
    let report = |args: &[&str]| {
        e.cmd(NOW)
            .env("HANDFORGE_GH", &gh)
            .arg("report")
            .args(args)
            .output()
            .unwrap()
    };
    // Without --yes and without a terminal, nothing is filed.
    let out = report(&["alpha", "--milestone", "m1", "check rejects valid output"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(!gh_log(&e).contains("issue create"));

    let out = report(&[
        "alpha",
        "--milestone",
        "m1",
        "check rejects valid output",
        "--yes",
    ]);
    assert!(out.status.success(), "{}", both(&out));
    let log = gh_log(&e);
    assert!(
        log.contains("issue create --repo armansarvardin/handforge --title Content issue: alpha m1: check rejects valid output --body-file - --label content-issue"),
        "{log}"
    );
    let body = &log[log.find("STDIN ").unwrap()..];
    for needed in [
        "`alpha`",
        "`m1`",
        "content version: dev",
        "check rejects valid output",
    ] {
        assert!(body.contains(needed), "{needed}: {body}");
    }
    // No curriculum text: brief, guide, hints, checks or review.
    for leaked in [
        "Brief v1",
        "Guide v1",
        "Pitfall",
        "Hint one",
        "Prints its first argument",
        "Answer one",
        "Question one",
        "First",
    ] {
        assert!(!body.contains(leaked), "{leaked} leaked: {body}");
    }

    let out = report(&["alpha", "--milestone", "m9", "x", "--yes"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
    let out = report(&["gamma", "x", "--yes"]);
    assert_eq!(out.status.code(), Some(1), "locked: {}", both(&out));
}
