//! The end-to-end weekly loop (task 15.3), as one learner would run it: a
//! temporary HOME, content installed from a fixture release channel, a
//! local anonymous smart-HTTP remote for the solution repository, and
//! `HANDFORGE_NOW` for the week that passes. Notifications go to a file, so
//! no desktop notification is shown.

mod common;

use std::fs;
use std::path::Path;
use std::process::Output;

use common::githttp::GitServer;
use common::http::Server;
use common::{Env, bump_docs};

/// Saturday before the first week.
const SAT: &str = "2027-01-02T10:00:00Z";
const SAT_LATER: &str = "2027-01-02T11:00:00Z";
/// Monday of week 2, when the second challenge is released.
const WEEK2: &str = "2027-01-11T10:00:00Z";

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn weekly_loop_end_to_end() {
    let e = Env::new();
    let releases = Server::start();
    releases.publish(&e.content, "0.1.0", None, false);
    let notes = e.home.join("notifications.jsonl");
    let run_in = |now: &str, cwd: &Path, args: &[&str], stdin: Option<String>| -> Output {
        let mut c = e.cmd_release(now, &releases.base);
        c.current_dir(cwd)
            .env("HANDFORGE_NOTIFIER", format!("file:{}", notes.display()))
            .args(args);
        if let Some(s) = stdin {
            c.write_stdin(s);
        }
        c.output().unwrap()
    };
    let ok = |now: &str, cwd: &Path, args: &[&str]| -> String {
        let out = run_in(now, cwd, args, None);
        assert!(out.status.success(), "{args:?}: {}", text(&out));
        text(&out)
    };

    // init --yes installs the published content.
    let ws = e.ws.display().to_string();
    let out = ok(SAT, &e.home, &["init", &ws, "--yes", "--timezone", "UTC"]);
    assert!(out.contains("installed content 0.1.0"), "{out}");
    assert_eq!(e.current_content(), "0.1.0");

    // status shows the first challenge.
    let out = ok(SAT, &e.ws, &["status"]);
    assert!(out.contains("Build alpha"), "{out}");

    // open --viewer html writes a self-contained page and opens it.
    ok(SAT, &e.ws, &["open", "--viewer", "html"]);
    let opened = e.opened();
    assert!(
        opened
            .last()
            .is_some_and(|p| p.ends_with("alpha-brief.html")),
        "{opened:?}"
    );

    // start creates the challenge repository from the starter.
    ok(SAT, &e.ws, &["start"]);
    let dir = e.ws.join("challenges/01-alpha");
    assert!(dir.join(".handforge-challenge.toml").is_file());

    // check fails on the unmodified starter.
    let out = run_in(SAT, &dir, &["check"], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("m1"), "{}", text(&out));

    // hint reveals the first hint of the milestone.
    let out = ok(SAT, &dir, &["hint", "--yes"]);
    assert!(out.contains("Hint one of m1 for alpha"), "{out}");

    // The Claude Code hook denies an agent edit of the learner's code.
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Edit",
        "tool_input": {"file_path": dir.join("src/main.rs"), "old_string": "a", "new_string": "b"},
        "cwd": dir,
    });
    let out = run_in(SAT, &dir, &["guard", "hook"], Some(payload.to_string()));
    assert!(out.status.success(), "{}", text(&out));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny", "{v}");

    // repo link to a public repository on the local smart-HTTP server.
    let git = GitServer::start();
    let url = git.create("learner/alpha.git");
    let out = ok(SAT, &dir, &["repo", "link", &url]);
    assert!(out.contains(&format!("linked `alpha` to {url}")), "{out}");

    // submit refuses commits that are not on the public remote.
    let out = run_in(SAT, &dir, &["submit"], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("nothing was evaluated"),
        "{}",
        text(&out)
    );
    assert!(e.events_of("evaluation_recorded").is_empty());

    // submit --push pushes, then evaluates the starter as incomplete.
    let out = run_in(SAT_LATER, &dir, &["submit", "--push"], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("verdict: incomplete"), "{}", text(&out));
    let evals = e.events_of("evaluation_recorded");
    assert_eq!(evals.len(), 1);
    assert_eq!(evals[0]["verdict"], "incomplete");
    assert_eq!(evals[0]["content_version"], "0.1.0");

    // roadmap lists what comes next.
    let out = ok(SAT_LATER, &e.ws, &["roadmap"]);
    assert!(out.contains("Build beta"), "{out}");

    // A week passes, and new content is published meanwhile: tick installs
    // it and releases the second challenge.
    bump_docs(&e.content, "beta");
    releases.publish(&e.content, "0.2.0", None, false);
    ok(WEEK2, &e.ws, &["tick"]);
    assert_eq!(e.current_content(), "0.2.0");
    let titles: Vec<String> = fs::read_to_string(&notes)
        .unwrap_or_default()
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            v["title"].as_str().unwrap().to_string()
        })
        .collect();
    assert!(
        titles.iter().any(|t| t == "Week 2: Build beta"),
        "{titles:?}"
    );
    let active = e.active_ids(WEEK2);
    assert!(active.contains(&"beta".to_string()), "{active:?}");
    let out = ok(WEEK2, &e.ws, &["start", "beta"]);
    assert!(e.ws.join("challenges/02-beta").is_dir(), "{out}");
}

/// The commands of the README's `sh` blocks, in order, without comments.
/// Install-only lines (`curl`, `install`, `cargo install`, variables) are
/// left out; `# … write the code yourself …` is kept as a marker.
fn readme_commands() -> Vec<String> {
    let readme = include_str!("../../../README.md");
    let mut out = Vec::new();
    let mut in_sh = false;
    for line in readme.lines() {
        if line.starts_with("```") {
            in_sh = line == "```sh";
            continue;
        }
        if !in_sh {
            continue;
        }
        let line = line.trim();
        if line.starts_with("# … write the code") {
            out.push("WRITE".to_string());
            continue;
        }
        let cmd = match line.find(" #") {
            Some(i) => line[..i].trim_end(),
            None => line,
        };
        if cmd.starts_with("handforge") || cmd.starts_with("cd ") || cmd.starts_with("git ") {
            out.push(cmd.to_string());
        }
    }
    out
}

/// Flags for commands that ask questions in a terminal; a test has none.
fn non_interactive(args: &mut Vec<String>) {
    let extra: &[&str] = match args.first().map(String::as_str) {
        Some("start") if args.iter().any(|a| a == "--create-repo") => &["--yes"],
        Some("hint") => &["--yes"],
        Some("complete") => &["--ai-use", "none", "--hand-written", "--no-retro"],
        _ => &[],
    };
    args.extend(extra.iter().map(|s| s.to_string()));
}

#[test]
fn readme_commands_run_as_written() {
    // Task 15.4: every command of the README quickstart and weekly loop runs
    // in a clean HOME, in order, against a fixture content release.
    let e = Env::new();
    let releases = Server::start();
    releases.publish(&e.content, "0.1.0", None, false);
    let git = GitServer::start();
    let bin = e.home.join("bin");
    let gh = git.fake_gh(&bin, "learner", true);
    let systemctl = bin.join("systemctl");
    fs::write(
        &systemctl,
        "#!/bin/sh\nif [ \"$2\" = show ]; then echo ActiveState=active; echo UnitFileState=enabled; fi\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
    let notes = e.home.join("notifications.jsonl");

    let commands = readme_commands();
    for needed in [
        "handforge init --yes",
        "handforge start --create-repo",
        "handforge check",
        "git push -u origin HEAD",
        "handforge submit",
        "handforge complete",
        "handforge notify install",
    ] {
        assert!(
            commands.iter().any(|c| c == needed),
            "README lacks `{needed}`: {commands:?}"
        );
    }

    let mut cwd = e.home.clone();
    let now = "2027-01-04T10:00:00Z";
    for line in &commands {
        if line == "WRITE" {
            // The learner writes the code (here: the harness test double).
            fs::write(cwd.join("main.sh"), common::toy_program(true)).unwrap();
            e.git(&cwd, &["add", "-A"]);
            e.git(&cwd, &["commit", "-qm", "my work"]);
            continue;
        }
        let words: Vec<String> = shell_words(line);
        match words[0].as_str() {
            "cd" => {
                let pattern = words[1].replacen('~', &e.home.display().to_string(), 1);
                let (dir, glob) = pattern.rsplit_once('/').unwrap();
                let prefix = glob.trim_end_matches('*');
                let found = fs::read_dir(dir)
                    .unwrap()
                    .flatten()
                    .map(|d| d.path())
                    .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
                    .unwrap_or_else(|| panic!("`{line}`: nothing matches"));
                cwd = found;
            }
            "git" => {
                let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
                e.git(&cwd, &args);
            }
            _ => {
                let mut args = words[1..].to_vec();
                non_interactive(&mut args);
                let out = e
                    .cmd_release(now, &releases.base)
                    .current_dir(&cwd)
                    .env("HANDFORGE_GH", &gh)
                    .env("HANDFORGE_SYSTEMCTL", &systemctl)
                    .env("XDG_CONFIG_HOME", e.home.join(".config"))
                    .env("HANDFORGE_NOTIFIER", format!("file:{}", notes.display()))
                    .args(&args)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "`{line}` failed:\n{}", text(&out));
            }
        }
    }
    // The loop really happened: alpha is complete.
    assert_eq!(e.events_of("challenge_completed").len(), 1);
}

/// Splits a README command line on spaces (they use no quoting).
fn shell_words(line: &str) -> Vec<String> {
    assert!(
        !line.contains(['"', '\'', '`', '$']),
        "unexpected quoting in `{line}`"
    );
    line.split_whitespace().map(str::to_string).collect()
}
