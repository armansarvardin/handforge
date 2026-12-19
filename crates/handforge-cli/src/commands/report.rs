//! `handforge report [id] [--milestone <m>] "<message>"`: report a content
//! problem (a wrong check, a broken link) as a `content-issue` issue on
//! `content.repo` through `gh`. The issue carries the challenge id, the
//! milestone id, the content and CLI versions and the learner's message,
//! never text from the brief, guide, hints or checks, so following the
//! repository spoils nothing.

use std::process::ExitCode;

use anyhow::Result;

use crate::cli::{Global, ReportArgs};
use crate::exit::{refused, usage};
use crate::gh::{self, Auth};
use crate::prompt;
use crate::session::Session;

pub const LABEL: &str = "content-issue";

/// The issue title and body.
pub fn issue(id: &str, milestone: Option<&str>, version: &str, message: &str) -> (String, String) {
    let first: String = message
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(60)
        .collect();
    let title = match milestone {
        Some(m) => format!("Content issue: {id} {m}: {first}"),
        None => format!("Content issue: {id}: {first}"),
    };
    let body = format!(
        "- challenge: `{id}`\n- milestone: {}\n- content version: {version}\n- handforge: {}\n\n{message}\n\n---\nFiled with `handforge report`. It names the challenge and milestone by id only, so this issue contains no challenge text.\n",
        milestone.map_or_else(|| "none".to_string(), |m| format!("`{m}`")),
        env!("CARGO_PKG_VERSION"),
    );
    (title, body)
}

pub fn run(g: &Global, a: ReportArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let (id, message) = match a.args.as_slice() {
        [message] => (s.unlocked_challenge(None)?, message.clone()),
        [id, message] => (s.unlocked_challenge(Some(id))?, message.clone()),
        _ => {
            return Err(usage(
                "usage: handforge report [id] [--milestone <m>] \"<message>\"",
            ));
        }
    };
    if message.trim().is_empty() {
        return Err(usage("describe the problem in the message"));
    }
    if let Some(m) = &a.milestone {
        let known = s
            .content
            .get(&id)
            .is_some_and(|ch| ch.manifest.milestones.iter().any(|x| &x.id == m));
        if !known {
            return Err(usage(format!("`{id}` has no milestone `{m}`")));
        }
    }
    let repo = s.ws.config.content.repo.clone();
    let (title, body) = issue(
        &id,
        a.milestone.as_deref(),
        &s.content.version,
        message.trim(),
    );
    match gh::auth() {
        Auth::Ok => {}
        Auth::NotLoggedIn => {
            return Err(refused(
                "`gh` is not logged in; run `gh auth login`, then `handforge report` again",
            ));
        }
        Auth::Missing => {
            return Err(refused(format!(
                "the GitHub CLI `gh` is not installed. Open an issue by hand at https://github.com/{repo}/issues/new with this text:\n\n{title}\n\n{body}"
            )));
        }
    }
    println!("{title}\n\n{body}");
    if !prompt::confirm(&format!("Open this public issue on {repo}?"), a.yes)? {
        println!("nothing was filed");
        return Ok(ExitCode::SUCCESS);
    }
    let base = [
        "issue",
        "create",
        "--repo",
        &repo,
        "--title",
        &title,
        "--body-file",
        "-",
    ];
    let mut with_label = base.to_vec();
    with_label.extend(["--label", LABEL]);
    let mut out = gh::run_with_input(&with_label, &body);
    if !out.as_ref().is_some_and(|o| o.status.success()) {
        // Without the label (missing in a fork, say), the issue still helps.
        out = gh::run_with_input(&base, &body);
        if out.as_ref().is_some_and(|o| o.status.success()) {
            eprintln!(
                "warning: filed without the `{LABEL}` label; a maintainer adds it to start a revision"
            );
        }
    }
    match out {
        Some(o) if o.status.success() => {
            let url = String::from_utf8_lossy(&o.stdout).trim().to_string();
            println!("filed {url}");
            Ok(ExitCode::SUCCESS)
        }
        Some(o) => Err(refused(format!(
            "`gh issue create` failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))),
        None => Err(refused("cannot run `gh`")),
    }
}
