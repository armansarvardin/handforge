//! The content pipeline's driver (`.github/scripts/pipeline.sh`) against the
//! pipeline fixture (`pipeline-fixture.sh`) with a fake Claude Code
//! (`fake-claude.sh`): no AI, no network, no secrets. The fixture
//! "reference" is a harness test double, not a challenge solution.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.github/scripts");

fn script(name: &str) -> PathBuf {
    Path::new(SCRIPTS).join(name)
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    out: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with_env(&[])
    }

    fn with_env(env: &[(&str, &str)]) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("fx");
        let out = Command::new("bash")
            .arg(script("pipeline-fixture.sh"))
            .arg(&dir)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        Fixture {
            out: tmp.path().join("out"),
            dir,
            _tmp: tmp,
        }
    }

    fn repo(&self) -> PathBuf {
        self.dir.join("handforge")
    }

    fn path_env() -> String {
        let bin = assert_cmd::cargo::cargo_bin("handforge");
        format!(
            "{}:{}",
            bin.parent().unwrap().display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    fn handforge(&self, args: &[&str]) -> Output {
        Command::new(assert_cmd::cargo::cargo_bin("handforge"))
            .current_dir(self.repo())
            .args(args)
            .output()
            .unwrap()
    }

    /// `author plan --json` for the fixture, written to a file.
    fn plan(&self) -> PathBuf {
        let out = self.handforge(&["author", "plan", "--json", "--today", "2027-01-04"]);
        assert!(out.status.success(), "{}", text(&out));
        let p = self.dir.join("plan.json");
        std::fs::write(&p, &out.stdout).unwrap();
        p
    }

    fn driver(&self, mode: &str, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let mut c = Command::new("bash");
        c.arg(script("pipeline.sh"))
            .args(args)
            .current_dir(self.repo())
            .env("PATH", Self::path_env())
            .env("HF_REPO", self.repo())
            .env("HF_REFERENCE", self.dir.join("handforge-reference"))
            .env("HF_OUT", &self.out)
            .env("HF_GATE_ARGS", "--local")
            .env("CLAUDE_BIN", script("fake-claude.sh"))
            .env("FAKE_CLAUDE_MODE", mode)
            .env("FAKE_CLAUDE_LOG", self.dir.join("claude.log"))
            .env("FAKE_PACKAGE", self.dir.join("package"))
            .env("FAKE_REFERENCE", self.dir.join("reference-double"))
            .env_remove("GITHUB_STEP_SUMMARY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
            // Gate rendering is skipped when tools are missing (--local).
            .env_remove("HANDFORGE_MMDC");
        for (k, v) in extra {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    fn result(&self, id: &str) -> serde_json::Value {
        let p = self.out.join(id).join("result.json");
        serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap()
    }

    fn claude_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("claude.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.split('\t').nth(2).unwrap_or("").to_string())
            .collect()
    }

    fn summary(&self, id: &str) -> String {
        let out = self.driver("good", &["summary", id], &[]);
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

#[test]
fn a_dry_run_writes_the_planned_challenge_and_passes_every_gate() {
    let f = Fixture::new();
    let plan = f.plan();
    let out = f.driver("good", &["run-plan", plan.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", text(&out));
    let log = text(&out);
    assert!(
        log.contains("toy-kv attempt 1: every gate passes; reviewing"),
        "{log}"
    );
    let r = f.result("toy-kv");
    assert_eq!(r["status"], "passed", "{r:#}\n{log}");
    assert_eq!(r["attempts"], 1);
    assert_eq!(r["branch"], "content/toy-kv");
    assert_eq!(r["resumed"], false);
    // One authoring call and one fresh review call.
    assert_eq!(
        f.claude_calls(),
        [
            "/handforge-author-challenge toy-kv",
            "/handforge-review-challenge toy-kv"
        ]
    );
    // Both checkouts hold a commit on the content branch; nothing was pushed.
    let git = |dir: &Path, args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    assert_eq!(
        git(&f.repo(), &["log", "-1", "--format=%s", "content/toy-kv"]),
        "content: author toy-kv (attempt 1)"
    );
    let reference = f.dir.join("handforge-reference");
    assert!(
        git(&reference, &["log", "-1", "--format=%s", "content/toy-kv"])
            .starts_with("reference: toy-kv")
    );
    assert_eq!(
        git(
            &f.dir.join("origin.git"),
            &["branch", "--list", "content/*"]
        ),
        ""
    );

    let s = f.summary("toy-kv");
    assert!(
        s.contains("Content pipeline: `toy-kv` — Build a toy key-value store (week 1)."),
        "{s}"
    );
    assert!(s.contains("| oracle | ✅ pass |"), "{s}");
    assert!(s.contains("| review | ✅ pass | lowest score 4"), "{s}");
    assert!(s.contains("| author 1 | claude-opus-5-5 | 12 |"), "{s}");
    assert!(s.contains("| **total** | | 16 |"), "{s}");
    assert!(
        !s.contains("fake issue"),
        "review findings must not reach the summary: {s}"
    );
}

#[test]
fn attempts_exhausted_reports_the_failing_gate() {
    let f = Fixture::new();
    let plan = f.plan();
    let out = f.driver("broken-oracle", &["run-plan", plan.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", text(&out));
    let r = f.result("toy-kv");
    assert_eq!(r["status"], "failed", "{r:#}");
    assert_eq!(
        r["attempts"], 2,
        "max_attempts from the fixture pipeline.toml"
    );
    assert_eq!(r["failing"], serde_json::json!(["oracle"]));
    // No review runs while the gates fail; the second attempt gets feedback.
    let calls = f.claude_calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls
            .iter()
            .all(|c| c.starts_with("/handforge-author-challenge"))
    );
    assert!(f.out.join("toy-kv/private/feedback-1.txt").is_file());
    let s = f.summary("toy-kv");
    assert!(
        s.contains("Not finished after 2 attempt(s); failing: oracle."),
        "{s}"
    );
    assert!(s.contains("| oracle | ❌ fail |"), "{s}");
}

#[test]
fn a_failing_review_goes_back_to_the_author() {
    let f = Fixture::new();
    let plan = f.plan();
    let out = f.driver("review-fail", &["run-plan", plan.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", text(&out));
    let r = f.result("toy-kv");
    assert_eq!(r["status"], "failed");
    assert_eq!(r["failing"], serde_json::json!(["review"]));
    let calls = f.claude_calls();
    assert_eq!(calls.len(), 4, "author, review, author, review: {calls:?}");
    assert!(
        text(&out).contains("the review fails (1 issues, 0 blockers)"),
        "{}",
        text(&out)
    );
}

#[test]
fn the_spending_cap_stops_the_run() {
    let f = Fixture::new();
    let plan = f.plan();
    let out = f.driver("cap", &["run-plan", plan.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", text(&out));
    let r = f.result("toy-kv");
    assert_eq!(r["status"], "cap");
    assert_eq!(r["attempts"], 1);
    let s = f.summary("toy-kv");
    assert!(s.contains("spending cap was reached"), "{s}");
    assert!(s.contains("| spending cap |"), "{s}");

    // A cap smaller than one call: nothing runs at all.
    let f = Fixture::new();
    let plan = f.plan();
    let out = f.driver(
        "good",
        &["run-plan", plan.to_str().unwrap()],
        &[("HF_BUDGET_USD", "0")],
    );
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(f.result("toy-kv")["status"], "cap");
    assert!(f.claude_calls().is_empty());
}

#[test]
fn a_second_run_resumes_from_the_pushed_branch() {
    let f = Fixture::new();
    let plan = f.plan();
    f.driver("broken-oracle", &["run-plan", plan.to_str().unwrap()], &[]);
    // The workflow pushes the unfinished branch (as a draft pull request).
    for (dir, remote) in [("handforge", "origin"), ("handforge-reference", "origin")] {
        let o = Command::new("git")
            .arg("-C")
            .arg(f.dir.join(dir))
            .args(["push", "-q", remote, "content/toy-kv"])
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o));
    }
    let out = f.driver("good", &["run-plan", plan.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", text(&out));
    let r = f.result("toy-kv");
    assert_eq!(r["status"], "passed", "{r:#}");
    assert_eq!(r["resumed"], true);
    assert!(text(&out).contains("toy-kv (week 1): resumed branch content/toy-kv"));
}

/// A fake `gh` that records each call (arguments NUL-separated, calls
/// separated by RS) and knows one pull request once it has been created.
fn fake_gh(f: &Fixture) -> PathBuf {
    let bin = f.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join("gh");
    let log = f.dir.join("gh.log");
    let state = f.dir.join("gh-pr");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nprintf '%s\\0' \"$@\" >> '{log}'\nprintf '\\036' >> '{log}'\ncase \"$1 $2\" in\n  'pr list') [ -f '{state}' ] && cat '{state}' ;;\n  'pr create') echo 7 > '{state}'; echo https://github.com/o/r/pull/7 ;;\n  'auth token') echo test-token ;;\nesac\nexit 0\n",
            log = log.display(),
            state = state.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

fn publish(f: &Fixture) -> (Output, Vec<Vec<String>>) {
    publish_with(f, &[])
}

fn publish_with(f: &Fixture, args: &[&str]) -> (Output, Vec<Vec<String>>) {
    let bin = fake_gh(f);
    let out = Command::new("bash")
        .arg(script("publish.sh"))
        .args(args)
        .env("PATH", format!("{}:{}", bin.display(), Fixture::path_env()))
        .env("HF_REPO", f.repo())
        .env("HF_REFERENCE", f.dir.join("handforge-reference"))
        .env("HF_OUT", &f.out)
        .env("GH_TOKEN", "test-token")
        .env("GITHUB_REPOSITORY", "owner/handforge")
        .env("HF_PUSH_URL", f.dir.join("origin.git"))
        .env("HF_REFERENCE_PUSH_PLAIN", "1")
        .env("RUN_URL", "https://example.com/run/1")
        .env_remove("REFERENCE_SSH_KEY_FILE")
        .output()
        .unwrap();
    let log = std::fs::read_to_string(f.dir.join("gh.log")).unwrap_or_default();
    let calls = log
        .split('\u{1e}')
        .filter(|c| !c.is_empty())
        .map(|c| {
            c.split('\0')
                .filter(|a| !a.is_empty())
                .map(str::to_string)
                .collect()
        })
        .collect();
    (out, calls)
}

fn arg_after<'a>(call: &'a [String], flag: &str) -> Option<&'a str> {
    call.iter()
        .position(|a| a == flag)
        .and_then(|i| call.get(i + 1))
        .map(String::as_str)
}

#[test]
fn publish_opens_an_auto_merging_pull_request() {
    let f = Fixture::new();
    let plan = f.plan();
    f.driver("good", &["run-plan", plan.to_str().unwrap()], &[]);
    let (out, calls) = publish(&f);
    assert!(out.status.success(), "{}", text(&out));
    let create = calls
        .iter()
        .find(|c| c[..2] == ["pr", "create"])
        .expect("a pull request");
    assert!(!create.contains(&"--draft".to_string()), "{create:?}");
    assert_eq!(
        arg_after(create, "--title"),
        Some("content: author toy-kv — Build a toy key-value store")
    );
    assert_eq!(arg_after(create, "--label"), Some("content-pipeline"));
    assert_eq!(arg_after(create, "--head"), Some("content/toy-kv"));
    let body = arg_after(create, "--body").unwrap();
    assert!(body.contains("| oracle | ✅ pass |"), "{body}");
    assert!(!body.contains("fake issue"), "{body}");
    let merge = calls
        .iter()
        .find(|c| c[..3] == ["pr", "merge", "7"])
        .expect("auto-merge");
    assert!(merge.contains(&"--auto".to_string()), "{merge:?}");
    // content-merged.yml finds the pull request from this subject.
    assert_eq!(
        arg_after(merge, "--subject"),
        Some("content: author toy-kv — Build a toy key-value store (#7)")
    );
    assert!(!calls.iter().any(|c| c[..2] == ["issue", "create"]));
    // No reviewer is requested.
    assert!(!calls.iter().flatten().any(|a| a.contains("reviewer")));
    // Both branches were pushed.
    for bare in ["origin.git", "reference.git"] {
        let o = Command::new("git")
            .arg("-C")
            .arg(f.dir.join(bare))
            .args(["branch", "--list", "content/toy-kv"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("content/toy-kv"),
            "{bare}"
        );
    }
}

#[test]
fn publish_keeps_a_failed_challenge_as_a_draft_with_an_issue() {
    let f = Fixture::new();
    let plan = f.plan();
    f.driver("broken-oracle", &["run-plan", plan.to_str().unwrap()], &[]);
    let (out, calls) = publish(&f);
    assert!(out.status.success(), "{}", text(&out));
    let create = calls.iter().find(|c| c[..2] == ["pr", "create"]).unwrap();
    assert!(create.contains(&"--draft".to_string()), "{create:?}");
    assert!(
        create.contains(&"needs-attention".to_string()),
        "{create:?}"
    );
    let issue = calls
        .iter()
        .find(|c| c[..2] == ["issue", "create"])
        .unwrap();
    assert_eq!(
        arg_after(issue, "--title"),
        Some("Content pipeline: `toy-kv` needs attention")
    );
    let body = arg_after(issue, "--body").unwrap();
    assert!(
        body.contains("failed the gate `oracle` after 2 attempt(s)"),
        "{body}"
    );
    assert!(body.contains("Draft pull request: #7"), "{body}");
    assert!(!calls.iter().any(|c| c[..2] == ["pr", "merge"]));
}

#[test]
fn an_unsupported_harness_blocks_the_plan_and_opens_one_issue() {
    let f = Fixture::with_env(&[("FIXTURE_HARNESS", "udp")]);
    let plan = f.plan();
    let plan: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(plan).unwrap()).unwrap();
    assert_eq!(
        plan["plan"]["challenges"],
        serde_json::json!([]),
        "{plan:#}"
    );
    assert_eq!(plan["plan"]["stop"]["kind"], "harness", "{plan:#}");
    let title = plan["plan"]["stop"]["issue_title"].as_str().unwrap();
    assert_eq!(
        title,
        "Content pipeline blocked: harness kind `udp` needed for week 1"
    );

    let (out, calls) = publish_with(&f, &["blocked", title]);
    assert!(out.status.success(), "{}", text(&out));
    let issue = calls
        .iter()
        .find(|c| c[..2] == ["issue", "create"])
        .expect("an issue");
    assert_eq!(arg_after(issue, "--title"), Some(title));
    assert_eq!(arg_after(issue, "--label"), Some("pipeline-blocked"));
    let body = arg_after(issue, "--body").unwrap();
    assert!(
        body.contains("[this run](https://example.com/run/1)"),
        "{body}"
    );
    // Nothing is pushed and no pull request is opened.
    assert!(!calls.iter().any(|c| c[0] == "pr"), "{calls:?}");
}

/// `pipeline-local.sh` without a container (`HF_LOCAL_NO_CONTAINER=1`): the
/// same host and container steps, with the tools on PATH.
fn local_run(f: &Fixture, args: &[&str], extra: &[(&str, &str)]) -> Output {
    let cache = f.dir.join("local-cache");
    let mut c = Command::new("bash");
    c.arg(script("pipeline-local.sh"))
        .args(args)
        .env("PATH", Fixture::path_env())
        .env("HF_LOCAL_NO_CONTAINER", "1")
        .env("HF_CACHE_DIR", &cache)
        .env("HF_GATE_ARGS", "--local")
        .env("CLAUDE_BIN", script("fake-claude.sh"))
        .env("FAKE_CLAUDE_LOG", f.dir.join("claude.log"))
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .env_remove("OPENROUTER_API_KEY")
        .env_remove("HANDFORGE_MMDC");
    for (k, v) in extra {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn work_dirs_left(f: &Fixture) -> usize {
    std::fs::read_dir(f.dir.join("local-cache"))
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("work."))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn a_local_fixture_run_writes_the_challenge_and_leaves_nothing_behind() {
    let f = Fixture::new();
    let summary = f.dir.join("summary.md");
    let out = local_run(
        &f,
        &["--fixture"],
        &[("HF_SUMMARY_OUT", summary.to_str().unwrap())],
    );
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("[local] toy-kv: passed after 1 attempt(s)"),
        "{t}"
    );
    assert!(t.contains("dry run: nothing was pushed"), "{t}");
    let s = std::fs::read_to_string(&summary).unwrap();
    assert!(s.contains("| oracle | ✅ pass |"), "{s}");
    assert!(!s.contains("fake issue"), "{s}");
    // The work directory (references, transcripts) is gone.
    assert_eq!(work_dirs_left(&f), 0);

    let out = local_run(&f, &["--fixture", "broken-oracle"], &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("toy-kv: failed after 2 attempt(s)"),
        "{}",
        text(&out)
    );
    let out = local_run(&f, &["--fixture", "blocked-harness"], &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains(
            "would open or update the issue \"Content pipeline blocked: harness kind `udp` needed for week 1\""
        ),
        "{}",
        text(&out)
    );
}

#[test]
fn a_local_run_publishes_from_clean_repositories() {
    let f = Fixture::new();
    let bin = fake_gh(&f);
    let env = f.dir.join("pipeline.env");
    std::fs::write(&env, "ANTHROPIC_API_KEY=test-only\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    let path = format!("{}:{}", bin.display(), Fixture::path_env());
    let out = local_run(
        &f,
        &["--today", "2027-01-04"],
        &[
            ("PATH", &path),
            ("HF_PIPELINE_ENV", env.to_str().unwrap()),
            ("HF_GITHUB_REPO", "owner/handforge"),
            ("HF_ORIGIN_URL", f.dir.join("origin.git").to_str().unwrap()),
            (
                "HF_REFERENCE_URL",
                f.dir.join("reference.git").to_str().unwrap(),
            ),
            ("FAKE_PACKAGE", f.dir.join("package").to_str().unwrap()),
            (
                "FAKE_REFERENCE",
                f.dir.join("reference-double").to_str().unwrap(),
            ),
        ],
    );
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("[local] toy-kv: passed after 1 attempt(s)"),
        "{t}"
    );
    assert!(t.contains("toy-kv: pull request #7"), "{t}");
    // Both branches reached their remotes, through the bundles.
    for bare in ["origin.git", "reference.git"] {
        let o = Command::new("git")
            .arg("-C")
            .arg(f.dir.join(bare))
            .args(["branch", "--list", "content/toy-kv"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("content/toy-kv"),
            "{bare}"
        );
    }
    let log = std::fs::read_to_string(f.dir.join("gh.log")).unwrap();
    assert!(log.contains("pr\0create\0"), "{log}");
    assert!(log.contains("--auto"), "{log}");
    assert_eq!(work_dirs_left(&f), 0);
}

#[test]
fn a_local_run_refuses_a_credential_file_others_can_read() {
    let f = Fixture::new();
    let env = f.dir.join("pipeline.env");
    std::fs::write(&env, "ANTHROPIC_API_KEY=test-only\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = local_run(
        &f,
        &["--check"],
        &[("HF_PIPELINE_ENV", env.to_str().unwrap())],
    );
    assert!(!out.status.success());
    assert!(
        text(&out).contains("is readable by others (mode 644)"),
        "{}",
        text(&out)
    );

    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = local_run(
        &f,
        &["--check"],
        &[("HF_PIPELINE_ENV", env.to_str().unwrap())],
    );
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("provider: anthropic, model: claude-opus-5-5"),
        "{t}"
    );
    assert!(t.contains("check passed"), "{t}");
    assert!(!t.contains("test-only"), "the key is never printed: {t}");
}

#[test]
fn openrouter_model_ids() {
    let out = Command::new("bash")
        .arg("-c")
        .arg(format!(
            "source <(sed -n '/^model_id()/,/^}}/p' {}); HF_PROVIDER=openrouter; \
             model_id claude-opus-5-5; model_id claude-opus-5; model_id anthropic/claude-sonnet-5.5; \
             HF_PROVIDER=anthropic; model_id claude-opus-5-5",
            script("pipeline.sh").display()
        ))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "anthropic/claude-opus-5.5\nanthropic/claude-opus-5\nanthropic/claude-sonnet-5.5\nclaude-opus-5-5\n"
    );
}
