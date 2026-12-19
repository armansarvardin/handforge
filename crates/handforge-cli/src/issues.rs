//! Release issues in the workspace's GitHub repository (`notify.github_issues`):
//! one issue per unlock with the milestone checklist, closed on completion or
//! skip. Pending operations are found by comparing the log's unlocks with its
//! `issue_opened` and `issue_closed` events, so a failed run is retried on
//! the next one. GitHub failures never block anything.

use handforge_core::events::EventKind;
use handforge_core::notify::{self, ReleaseFacts};
use handforge_core::ports::IssueTracker;
use handforge_core::progress::ChallengeProgress;

use crate::gh::{self, Auth, GhIssues};
use crate::git::Git;
use crate::session::Session;

pub const LABEL: &str = "handforge";

/// `owner/name` of the repository that receives release issues:
/// `notify.issues_repo`, or the workspace's GitHub `origin`.
pub fn repository(s: &Session) -> Option<String> {
    if let Some(r) =
        s.ws.config
            .notify
            .issues_repo
            .clone()
            .filter(|r| !r.is_empty())
    {
        return Some(r);
    }
    let origin = Git::remote_url(&s.ws.root, "origin")?;
    let url = handforge_core::repo::normalize(&origin).ok()?.url;
    let rest = url.strip_prefix("https://github.com/")?;
    let rest = rest.trim_end_matches('/');
    Some(rest.strip_suffix(".git").unwrap_or(rest).to_string())
}

/// Catalog facts for a challenge's notification or issue.
pub fn facts<'a>(s: &'a Session, c: &'a ChallengeProgress) -> Option<ReleaseFacts<'a>> {
    let m = &s.content.get(&c.id)?.manifest;
    Some(ReleaseFacts {
        week: c.seq,
        id: &c.id,
        title: &m.title,
        difficulty: m.difficulty,
        core_hours: m.hours.as_ref().map(|h| h.core),
        real_world_system: m.real_world_system.as_deref(),
    })
}

/// Opens issues for active challenges that have none and closes the issues
/// of completed or skipped challenges. Returns warnings to show or log.
pub fn sync(s: &mut Session) -> Vec<String> {
    if !s.ws.config.notify.github_issues {
        return vec![];
    }
    let Some(repo) = repository(s) else {
        return vec![
            "GitHub release issues are enabled, but there is no repository for them: set `notify.issues_repo` in handforge.toml or add a GitHub `origin` to the workspace".into(),
        ];
    };
    let p = s.progress();
    let to_open: Vec<&ChallengeProgress> = p
        .challenges
        .iter()
        .filter(|c| c.is_active() && c.issue.is_none())
        .collect();
    let to_close: Vec<&ChallengeProgress> = p
        .challenges
        .iter()
        .filter(|c| !c.is_active() && c.issue.as_ref().is_some_and(|i| !i.closed))
        .collect();
    if to_open.is_empty() && to_close.is_empty() {
        return vec![];
    }
    match gh::auth() {
        Auth::Ok => {}
        Auth::NotLoggedIn => {
            return vec![
                "cannot update GitHub release issues: `gh` is not logged in. Run `gh auth login`; handforge catches up on the next run".into(),
            ];
        }
        Auth::Missing => {
            return vec![
                "cannot update GitHub release issues: the GitHub CLI `gh` is not installed (https://cli.github.com); handforge catches up once it is".into(),
            ];
        }
    }
    let tracker = GhIssues;
    let mut warnings = Vec::new();
    let mut events = Vec::new();
    if !to_open.is_empty() {
        gh::ensure_label(&repo, LABEL, "5319e7", "Weekly handforge challenge");
    }
    for c in to_open {
        let Some(f) = facts(s, c) else { continue };
        let milestones: Vec<(&str, &str, bool)> = s
            .content
            .get(&c.id)
            .map(|ch| {
                ch.manifest
                    .milestones
                    .iter()
                    .map(|m| (m.id.as_str(), m.title.as_str(), m.core))
                    .collect()
            })
            .unwrap_or_default();
        let title = notify::release_title(f.week, f.title);
        match tracker.open(
            &repo,
            &title,
            &notify::issue_body(&f, &milestones),
            &[LABEL],
        ) {
            Ok((number, url)) => events.push(EventKind::IssueOpened {
                challenge: c.id.clone(),
                repo: repo.clone(),
                number,
                url,
            }),
            Err(e) => warnings.push(format!(
                "could not open the release issue for `{}`: {e}; handforge retries on the next run",
                c.id
            )),
        }
    }
    for c in to_close {
        let issue = c.issue.as_ref().expect("filtered");
        let comment = match &c.completed {
            Some(done) => notify::completed_comment(
                &s.format_local(done.at),
                done.repo_url
                    .as_deref()
                    .zip(done.commit.as_deref())
                    .map(|(u, sha)| notify::commit_link(u, sha)),
                &format!("journal/{}.md", c.numbered_slug()),
            ),
            None => notify::skipped_comment(&s.format_local(s.now)),
        };
        match tracker.close(&issue.repo, issue.number, &comment) {
            Ok(()) => events.push(EventKind::IssueClosed {
                challenge: c.id.clone(),
                repo: issue.repo.clone(),
                number: issue.number,
            }),
            Err(e) => warnings.push(format!(
                "could not close release issue #{} for `{}`: {e}; handforge retries on the next run",
                issue.number, c.id
            )),
        }
    }
    if let Err(e) = s.append(events) {
        warnings.push(format!("could not record the issue changes: {e:#}"));
    }
    warnings
}
