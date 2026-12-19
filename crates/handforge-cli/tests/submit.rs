//! Public solution repositories, `submit`, `complete` and `verify`
//! (submission-evaluation spec), against a local git smart-HTTP server that
//! serves repositories anonymously or answers 401 like a private repository.

mod common;

use std::fs;
use std::path::PathBuf;

use common::githttp::{Access, GitServer};
use common::{Env, toy_program};

const NOW: &str = "2027-01-02T11:00:00Z";

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn both(out: &std::process::Output) -> String {
    format!("{}{}", stdout(out), stderr(out))
}

struct Setup {
    e: Env,
    srv: GitServer,
    dir: PathBuf,
    url: String,
}

impl Setup {
    fn run(&self, args: &[&str]) -> std::process::Output {
        self.e.cmd_at(NOW, &self.dir).args(args).output().unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        self.e.git(&self.dir, args)
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_string()
    }

    /// Writes the toy program, commits it and pushes.
    fn commit_program(&self, m2: bool, message: &str) {
        fs::write(self.dir.join("main.sh"), toy_program(m2)).unwrap();
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", message]);
    }

    fn push(&self) {
        self.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    }
}

/// Init, start `alpha` with a toy program committed (`m1` only, or `m1` and
/// `m2`), and a public repository on the test server that is not linked yet.
fn started(m2: bool) -> Setup {
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let dir = e.ws.join("challenges/01-alpha");
    let srv = GitServer::start();
    let url = srv.create("alice/alpha.git");
    let s = Setup { e, srv, dir, url };
    s.commit_program(m2, "my work");
    s
}

/// [`started`], linked to the repository and pushed.
fn linked(m2: bool) -> Setup {
    let s = started(m2);
    let out = s.run(&["repo", "link", &s.url]);
    assert!(out.status.success(), "{}", both(&out));
    s.push();
    s
}

fn evaluations(e: &Env) -> Vec<serde_json::Value> {
    e.events_of("evaluation_recorded")
}

#[test]
fn linking_an_existing_repository() {
    let s = started(true);
    let out = s.run(&["repo", "link", &s.url]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stdout(&out).contains(&format!("linked `alpha` to {} (path .)", s.url)),
        "{}",
        both(&out)
    );
    let linked = s.e.events_of("repo_linked");
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0]["challenge"], "alpha");
    assert_eq!(linked[0]["url"], s.url.as_str());
    // The marker records the link (committed), and origin is added.
    let marker = fs::read_to_string(s.dir.join(".handforge-challenge.toml")).unwrap();
    assert!(marker.contains(&s.url), "{marker}");
    assert!(s.git(&["status", "--porcelain"]).trim().is_empty());
    assert_eq!(s.git(&["remote", "get-url", "origin"]).trim(), s.url);

    let out = s.run(&["repo", "status"]);
    assert!(out.status.success(), "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains(&format!("repository  {}", s.url)), "{text}");
    assert!(text.contains("path        ."), "{text}");

    let out = s.run(&["repo", "status", "--check", "--json"]);
    let rows: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rows[0]["url"], s.url.as_str());
    assert_eq!(rows[0]["path"], ".");
    assert_eq!(rows[0]["public"], "public");

    // Linking the same repository again records nothing new.
    s.run(&["repo", "link", &s.url]);
    assert_eq!(s.e.events_of("repo_linked").len(), 1);
}

#[test]
fn a_path_links_a_subdirectory() {
    let s = started(true);
    let out = s.run(&["repo", "link", &s.url, "--path", "alpha/"]);
    assert!(out.status.success(), "{}", both(&out));
    assert_eq!(s.e.events_of("repo_linked")[0]["path"], "alpha");
    let out = s.run(&["repo", "link", &s.url, "--path", "../up"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
}

#[test]
fn ssh_remote_normalized() {
    // `git@host:owner/repo.git` is checked as `https://host/owner/repo.git`.
    // Nothing serves HTTPS on 127.0.0.1, so the check fails as unreachable,
    // which shows the normalized URL was the one checked.
    let s = started(true);
    let out = s.run(&["repo", "link", "git@127.0.0.1:alice/alpha.git"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(
        err.contains(
            "checks and evaluates the anonymous HTTPS URL https://127.0.0.1/alice/alpha.git"
        ),
        "{err}"
    );
    assert!(err.contains("cannot reach"), "{err}");
    assert!(s.e.events_of("repo_linked").is_empty());
}

#[test]
fn private_repository_refused() {
    let s = started(true);
    s.srv.set_access("alice/alpha.git", Access::Private);
    let out = s.run(&["repo", "link", &s.url]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(
        stderr(&out).contains("Challenge repositories must be public"),
        "{}",
        both(&out)
    );
    assert!(s.e.events_of("repo_linked").is_empty());
    let marker = fs::read_to_string(s.dir.join(".handforge-challenge.toml")).unwrap();
    assert!(!marker.contains(&s.url), "{marker}");
    assert!(s.git(&["remote"]).trim().is_empty());

    // `start --repo` checks before anything is created.
    let e = &s.e;
    let out = e
        .cmd("2027-01-11T10:00:00Z")
        .args(["start", "beta", "--repo", &s.url])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(!e.ws.join("challenges/02-beta").exists());
}

#[test]
fn repository_made_private_later() {
    let s = linked(true);
    s.srv.set_access("alice/alpha.git", Access::Private);
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(
        err.contains("Challenge repositories must be public"),
        "{err}"
    );
    assert!(!err.contains("evaluating"), "{err}");
    assert!(evaluations(&s.e).is_empty());
}

#[test]
fn submit_needs_a_linked_repository() {
    let s = started(true);
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(
        stderr(&out).contains("no public repository linked"),
        "{}",
        both(&out)
    );
}

#[test]
fn arc_parts_share_the_repository() {
    let e = Env::new();
    e.init(&["--max-active", "4"]);
    e.cmd(NOW).arg("start").assert().success();
    let srv = GitServer::start();
    let url = srv.create("alice/handforge-kv.git");
    // 01-11 unlocks beta, 01-18 kv-proto, 01-25 kv-persist.
    let out = e
        .cmd("2027-01-18T10:00:00Z")
        .args(["start", "kv-proto", "--repo", &url])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    assert!(stdout(&out).contains("linked `kv-proto`"), "{}", both(&out));
    let out = e
        .cmd("2027-01-25T10:00:00Z")
        .args(["start", "kv-persist"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stdout(&out).contains(&format!(
            "linked `kv-persist` to the arc's repository {url}"
        )),
        "{}",
        both(&out)
    );
    let linked: Vec<(String, String)> = e
        .events_of("repo_linked")
        .iter()
        .map(|l| {
            (
                l["challenge"].as_str().unwrap().to_string(),
                l["url"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        linked,
        vec![
            ("kv-proto".into(), url.clone()),
            ("kv-persist".into(), url.clone())
        ]
    );
}

#[test]
fn create_on_start() {
    let e = Env::new();
    e.init(&[]);
    let srv = GitServer::start();
    let gh = srv.fake_gh(&e.home.join("bin"), "alice", true);
    let out = e
        .cmd(NOW)
        .env("HANDFORGE_GH", &gh)
        .args(["start", "alpha", "--create-repo", "--yes"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    let url = format!("{}/alice/handforge-alpha", srv.base);
    assert!(
        stdout(&out).contains(&format!("created the public repository {url}")),
        "{}",
        both(&out)
    );
    // No origin-mismatch warning: origin has `.git`, the printed URL has not.
    assert!(!stderr(&out).contains("warning: origin"), "{}", both(&out));
    assert!(srv.root.join("alice/handforge-alpha.git/HEAD").is_file());
    let dir = e.ws.join("challenges/01-alpha");
    assert_eq!(
        e.git(&dir, &["remote", "get-url", "origin"]).trim(),
        format!("{url}.git")
    );
    let linked = e.events_of("repo_linked");
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0]["url"], url.as_str());
    let log = fs::read_to_string(e.home.join("bin/gh.log")).unwrap();
    assert!(
        log.contains("repo create alice/handforge-alpha --public --source"),
        "{log}"
    );

    // Without `--yes` and without a terminal, nothing is created.
    let out = e
        .cmd("2027-01-11T10:00:00Z")
        .env("HANDFORGE_GH", &gh)
        .args(["start", "beta", "--create-repo"])
        .output()
        .unwrap();
    assert!(stderr(&out).contains("Pass --yes"), "{}", both(&out));
    assert!(!srv.root.join("alice/handforge-beta.git").exists());
}

#[test]
fn create_uses_the_configured_owner_and_prefix() {
    let e = Env::new();
    e.init(&[]);
    let cfg = e.ws.join("handforge.toml");
    let text = fs::read_to_string(&cfg)
        .unwrap()
        .replace("owner = \"\"", "owner = \"acme\"")
        .replace("prefix = \"handforge-\"", "prefix = \"hf-\"");
    fs::write(&cfg, text).unwrap();
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let srv = GitServer::start();
    let gh = srv.fake_gh(&e.home.join("bin"), "alice", true);
    let dir = e.ws.join("challenges/01-alpha");
    let out = e
        .cmd_at(NOW, &dir)
        .env("HANDFORGE_GH", &gh)
        .args(["repo", "create", "--yes"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", both(&out));
    assert!(srv.root.join("acme/hf-alpha.git").is_dir());
    let log = fs::read_to_string(e.home.join("bin/gh.log")).unwrap();
    assert!(!log.contains("api user"), "{log}");
    // A second create refuses: the challenge is linked already.
    let out = e
        .cmd_at(NOW, &dir)
        .env("HANDFORGE_GH", &gh)
        .args(["repo", "create", "--yes"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("already linked"), "{}", both(&out));
}

#[test]
fn gh_not_available() {
    let s = started(true);
    let out =
        s.e.cmd_at(NOW, &s.dir)
            .env("HANDFORGE_GH", s.e.home.join("no-such-gh"))
            .args(["repo", "create", "--yes"])
            .output()
            .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(err.contains("not installed"), "{err}");
    assert!(err.contains("Create a public repository by hand"), "{err}");
    assert!(err.contains("handforge repo link <url>"), "{err}");

    let gh = s.srv.fake_gh(&s.e.home.join("bin"), "alice", false);
    let out =
        s.e.cmd_at(NOW, &s.dir)
            .env("HANDFORGE_GH", &gh)
            .args(["repo", "create", "--yes"])
            .output()
            .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(err.contains("not logged in"), "{err}");
    assert!(err.contains("handforge repo link <url>"), "{err}");
    assert!(s.e.events_of("repo_linked").is_empty());
}

#[test]
fn unpushed_commits() {
    let s = linked(true);
    fs::write(s.dir.join("NOTES.md"), "more notes\n").unwrap();
    s.git(&["commit", "-qam", "notes"]);
    fs::write(s.dir.join("NOTES.md"), "even more notes\n").unwrap();
    s.git(&["commit", "-qam", "notes again"]);
    // Refresh the remote-tracking ref, as `git fetch` would.
    s.git(&["fetch", "-q", "origin"]);
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(
        err.contains(&format!(
            "2 commits of {} are not on the public remote",
            &s.head()[..7]
        )),
        "{err}"
    );
    assert!(err.contains("`git push`"), "{err}");
    assert!(err.contains("`handforge submit --push`"), "{err}");
    assert!(err.contains("nothing was evaluated"), "{err}");
    assert!(evaluations(&s.e).is_empty());

    // `--push` pushes first, then evaluates.
    let out = s.run(&["submit", "--push"]);
    assert!(out.status.success(), "{}", both(&out));
    assert_eq!(evaluations(&s.e)[0]["commit"], s.head().as_str());
}

#[test]
fn uncommitted_changes() {
    let s = linked(true);
    // A broken, uncommitted edit: the pushed commit is what gets evaluated.
    fs::write(s.dir.join("main.sh"), "#!/bin/sh\necho broken\n").unwrap();
    let out = s.run(&["submit"]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stderr(&out).contains("uncommitted changes are not part of the evaluation"),
        "{}",
        both(&out)
    );
    let ev = &evaluations(&s.e)[0];
    assert_eq!(ev["commit"], s.head().as_str());
    assert_eq!(ev["verdict"], "pass");
}

#[test]
fn submitting_a_specific_tag() {
    let s = linked(true);
    s.git(&["tag", "-a", "v1.0", "-m", "first version"]);
    s.git(&["push", "-q", "origin", "v1.0"]);
    let tagged = s.head();
    // A later commit breaks m2 and is pushed too.
    s.commit_program(false, "break m2");
    s.push();
    let out = s.run(&["submit", "--ref", "v1.0"]);
    assert!(out.status.success(), "{}", both(&out));
    let ev = &evaluations(&s.e)[0];
    assert_eq!(ev["commit"], tagged.as_str());
    assert_eq!(ev["verdict"], "pass");
    // HEAD fails m2.
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert_eq!(evaluations(&s.e)[1]["verdict"], "incomplete");

    let out = s.run(&["submit", "--ref", "no-such-ref"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
}

/// Sets alpha's build command in the content track.
fn set_build(e: &Env, build: &str) {
    let p = e.content.join("challenges/alpha/challenge.toml");
    let text = fs::read_to_string(&p)
        .unwrap()
        .replace("build = \"true\"", &format!("build = \"{build}\""));
    fs::write(p, text).unwrap();
}

#[test]
fn build_depends_on_an_untracked_file() {
    let s = linked(true);
    set_build(&s.e, "test -f secret.txt");
    fs::write(s.dir.join("secret.txt"), "never committed\n").unwrap();
    let out = s.run(&["check", "--all"]);
    assert!(out.status.success(), "local check: {}", both(&out));
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    assert!(
        stdout(&out).contains(&format!(
            "the build failed from a clean checkout of the pushed commit {}",
            &s.head()[..7]
        )),
        "{}",
        both(&out)
    );
    assert_eq!(evaluations(&s.e)[0]["verdict"], "build_failed");
}

#[test]
fn build_time_limit() {
    let s = linked(true);
    set_build(&s.e, "sleep 30");
    let cfg = s.e.ws.join("handforge.toml");
    let text = fs::read_to_string(&cfg).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("build_timeout"))
        .unwrap()
        .to_string();
    fs::write(&cfg, text.replace(&line, "build_timeout = \"2s\"")).unwrap();
    let started = std::time::Instant::now();
    let out = s.run(&["submit"]);
    assert!(
        started.elapsed().as_secs() < 25,
        "the build was not stopped"
    );
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains("verdict: build timed out"), "{}", both(&out));
    assert!(
        text.contains("longer than the 2.0 s limit"),
        "{}",
        both(&out)
    );
    assert_eq!(evaluations(&s.e)[0]["verdict"], "build_failed");
}

#[test]
fn partial_pass() {
    let s = linked(false);
    let out = s.run(&["submit"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let ev = &evaluations(&s.e)[0];
    assert_eq!(ev["commit"], s.head().as_str());
    assert_eq!(ev["url"], s.url.as_str());
    assert_eq!(ev["content_version"], "dev");
    assert_eq!(ev["verdict"], "incomplete");
    let outcomes: Vec<(String, bool)> = ev["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["milestone"].as_str().unwrap().to_string(),
                m["passed"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(outcomes, vec![("m1".into(), true), ("m2".into(), false)]);
    let text = stdout(&out);
    assert!(
        text.contains("verdict: incomplete — not every core milestone passes yet"),
        "{text}"
    );
    // m1 counts as verified.
    let st = s.e.status_json(NOW);
    assert_eq!(
        st["active"][0]["verified_passes"],
        serde_json::json!(["m1"])
    );
    assert_eq!(
        st["active"][0]["latest_evaluation"]["verdict"],
        "incomplete"
    );
    // Not completable.
    let out = s.run(&["complete", "--ai-use", "none", "--hand-written"]);
    assert_eq!(out.status.code(), Some(1));
}

/// The milestone table and verdict of a text report, with the commit
/// replaced.
fn report_tail(text: &str, sha: &str) -> String {
    let start = text.find("milestones:").expect("milestone table");
    text[start..].replace(&sha[..7], "<sha>")
}

#[test]
fn report_for_a_passing_submission() {
    let s = linked(true);
    let out = s.run(&["submit"]);
    assert!(out.status.success(), "{}", both(&out));
    let text = stdout(&out);
    let sha = s.head();
    assert!(
        text.starts_with(&format!(
            "evaluated {} at {} (content dev)",
            s.url,
            &sha[..7]
        )),
        "{text}"
    );
    assert_eq!(
        report_tail(&text, &sha),
        "milestones:\n  m1   core     passed          First\n  m2   core     passed          Second\n\nverdict: pass — every core milestone passes\nEvery core milestone passes. Record the completion with `handforge complete alpha`.\n"
    );
    // Not completed by submit alone without a terminal.
    assert!(s.e.events_of("challenge_completed").is_empty());

    let out = s.run(&["submit", "--json"]);
    assert!(out.status.success(), "{}", both(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["verdict"], "pass");
    assert_eq!(doc["commit"], sha.as_str());
    assert_eq!(doc["url"], s.url.as_str());
    assert_eq!(doc["path"], ".");
    assert_eq!(doc["milestones"].as_array().unwrap().len(), 2);
    assert!(doc["checks"]["milestones"].is_array(), "{doc}");
}

#[test]
fn stretch_performance_milestone_not_yet_passed() {
    // beta: m3 is a stretch performance milestone gated by a benchmark. A
    // threshold no machine meets leaves it "not yet passed"; the core
    // milestones still pass.
    let e = Env::new();
    e.init(&[]);
    e.cmd(NOW).args(["start", "alpha"]).assert().success();
    let t = "2027-01-11T10:00:00Z";
    e.cmd(t).args(["start", "beta"]).assert().success();
    fs::write(
        e.content.join("challenges/beta/bench.toml"),
        common::bench_toml(1e12),
    )
    .unwrap();
    let dir = e.ws.join("challenges/02-beta");
    fs::write(dir.join("main.sh"), toy_program(true)).unwrap();
    e.git(&dir, &["add", "-A"]);
    e.git(&dir, &["commit", "-qm", "my work"]);
    let srv = GitServer::start();
    let url = srv.create("alice/beta.git");
    e.cmd_at(t, &dir)
        .args(["repo", "link", &url])
        .assert()
        .success();
    e.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let out = e.cmd_at(t, &dir).arg("submit").output().unwrap();
    assert!(out.status.success(), "{}", both(&out));
    let text = stdout(&out);
    let sha = e.git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
    let tail = report_tail(&text, &sha);
    assert!(
        tail.starts_with("milestones:\n  m1   core     passed          First\n  m2   core     passed          Second\n  m3   stretch  not yet passed  Fast\n"),
        "{tail}"
    );
    assert!(text.contains("root"), "bench results are shown: {text}");
    let ev = &e.events_of("evaluation_recorded")[0];
    assert_eq!(ev["verdict"], "pass");
    assert_eq!(ev["bench"].as_array().unwrap().len(), 1, "{ev}");
}

#[test]
fn local_checks_pass_but_nothing_evaluated() {
    let s = linked(true);
    let out = s.run(&["check", "--all"]);
    assert!(out.status.success(), "{}", both(&out));
    let out = s.run(&["complete", "--ai-use", "none", "--hand-written"]);
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let err = stderr(&out);
    assert!(err.contains("has no passing evaluation"), "{err}");
    assert!(err.contains("passing `handforge submit`"), "{err}");
    assert!(s.e.events_of("challenge_completed").is_empty());
}

fn journal(e: &Env) -> PathBuf {
    e.ws.join("journal/01-alpha.md")
}

#[test]
fn complete_after_a_passing_submission() {
    let s = linked(true);
    assert!(s.run(&["submit"]).status.success());
    let sha = s.head();
    // Non-interactive completion needs the AI-use report.
    let out = s.run(&["complete"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
    assert!(stderr(&out).contains("--ai-use"), "{}", both(&out));

    let out = s.run(&["complete", "--ai-use", "none", "--hand-written"]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stdout(&out).contains(&format!("{} at {}", s.url, &sha[..7])),
        "{}",
        both(&out)
    );
    let done = &s.e.events_of("challenge_completed")[0];
    assert_eq!(done["challenge"], "alpha");
    assert_eq!(done["repo_url"], s.url.as_str());
    assert_eq!(done["commit"], sha.as_str());
    assert_eq!(done["ai_use"], "none");
    assert_eq!(done["pledge"], true);
    // The retro is created from the template and opened in $EDITOR.
    let retro = fs::read_to_string(journal(&s.e)).unwrap();
    for heading in [
        "## What I built",
        "## What I learned",
        "## What was hard",
        "## How production systems differ",
        "## What I would optimize next",
    ] {
        assert!(retro.contains(heading), "{retro}");
    }
    assert!(retro.contains(&sha[..7]), "{retro}");
    assert_eq!(s.e.opened().last(), Some(&journal(&s.e)));
    assert!(!s.e.active_ids(NOW).contains(&"alpha".to_string()));

    let out = s.run(&["complete", "alpha", "--ai-use", "none", "--hand-written"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("already completed"), "{}", both(&out));
}

#[test]
fn existing_retro_kept() {
    let s = linked(true);
    assert!(s.run(&["submit"]).status.success());
    fs::create_dir_all(journal(&s.e).parent().unwrap()).unwrap();
    fs::write(journal(&s.e), "my own retro\n").unwrap();
    let out = s.run(&[
        "complete",
        "--ai-use",
        "explanations-only",
        "--hand-written",
        "--no-retro",
    ]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stdout(&out).contains("kept your existing retro journal/01-alpha.md"),
        "{}",
        both(&out)
    );
    assert_eq!(fs::read_to_string(journal(&s.e)).unwrap(), "my own retro\n");
    assert!(s.e.opened().is_empty(), "--no-retro opens no editor");
}

#[test]
fn honest_generated_code_report() {
    let s = linked(true);
    assert!(s.run(&["submit"]).status.success());
    let out = s.run(&["complete", "--ai-use", "generated-code", "--no-retro"]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(stdout(&out).contains("recorded honestly"), "{}", both(&out));
    let done = &s.e.events_of("challenge_completed")[0];
    assert_eq!(done["ai_use"], "generated-code");
    assert_eq!(done["pledge"], false);
    // Without --hand-written, "none" is not accepted non-interactively.
    let s2 = linked(true);
    assert!(s2.run(&["submit"]).status.success());
    let out = s2.run(&["complete", "--ai-use", "none", "--no-retro"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
    assert!(s2.e.events_of("challenge_completed").is_empty());
}

fn completed(s: &Setup) {
    assert!(s.run(&["submit"]).status.success());
    let out = s.run(&[
        "complete",
        "--ai-use",
        "none",
        "--hand-written",
        "--no-retro",
    ]);
    assert!(out.status.success(), "{}", both(&out));
}

#[test]
fn verify_passes_then_repository_deleted() {
    let s = linked(true);
    completed(&s);
    let sha = s.head();
    let out = s.e.cmd(NOW).args(["verify", "alpha"]).output().unwrap();
    assert!(out.status.success(), "{}", both(&out));
    assert!(
        stdout(&out).contains(&format!("alpha at {}: pass", &sha[..7])),
        "{}",
        both(&out)
    );

    s.srv.delete("alice/alpha.git");
    let out = s.e.cmd(NOW).args(["verify", "alpha"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains("unverifiable"), "{text}");
    assert!(text.contains("The completion stays recorded"), "{text}");
    let v = s.e.events_of("verification_recorded");
    assert_eq!(v.len(), 2);
    assert_eq!(v[0]["outcome"], "pass");
    assert_eq!(v[1]["outcome"], "unreachable");
    assert_eq!(v[1]["commit"], sha.as_str());
    assert_eq!(s.e.events_of("challenge_completed").len(), 1);
}

#[test]
fn newer_checks_after_a_content_update() {
    let s = linked(true);
    completed(&s);
    // A content update adds a case the evaluated commit does not handle.
    let m1 = s.e.content.join("challenges/alpha/checks/m1.toml");
    let mut checks = fs::read_to_string(&m1).unwrap();
    checks.push_str("\n[[case]]\nid = \"two-words\"\nexplains = \"Prints both arguments.\"\nargs = [\"a\", \"b\"]\nexpect.stdout = \"a b\\n\"\n");
    fs::write(&m1, checks).unwrap();
    let out = s.e.cmd(NOW).args(["verify", "--all"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains("regressed"), "{text}");
    assert!(text.contains("m1 two-words"), "{text}");
    let v = &s.e.events_of("verification_recorded")[0];
    assert_eq!(v["outcome"], "regressed");
    assert_eq!(s.e.events_of("challenge_completed").len(), 1);

    let out = s.e.cmd(NOW).arg("verify").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
}

#[test]
fn notice_missing() {
    let s = linked(true);
    s.git(&["rm", "-q", "llms.txt"]);
    s.git(&["commit", "-qm", "drop llms.txt"]);
    s.push();
    let out = s.run(&["submit"]);
    assert!(
        out.status.success(),
        "the verdict is unchanged: {}",
        both(&out)
    );
    let err = stderr(&out);
    assert!(
        err.contains("does not tell AI agents that the challenge is human-only"),
        "{err}"
    );
    assert!(err.contains("`llms.txt`"), "{err}");
    assert!(!err.contains("`AGENTS.md`"), "{err}");
    assert!(err.contains("handforge repo guard"), "{err}");
    assert_eq!(evaluations(&s.e)[0]["verdict"], "pass");

    // `repo guard` restores and commits the notice; after a push the
    // warning is gone.
    let out = s.run(&["repo", "guard"]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(stdout(&out).contains("restored llms.txt"), "{}", both(&out));
    assert!(s.dir.join("llms.txt").is_file());
    assert!(s.git(&["status", "--porcelain"]).trim().is_empty());
    s.push();
    let out = s.run(&["submit"]);
    assert!(out.status.success(), "{}", both(&out));
    assert!(!stderr(&out).contains("human-only"), "{}", both(&out));
    let out = s.run(&["repo", "guard"]);
    assert!(stdout(&out).contains("up to date"), "{}", both(&out));
}
