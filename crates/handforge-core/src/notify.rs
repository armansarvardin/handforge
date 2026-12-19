//! The text of release notifications and release issues. Pure functions:
//! the CLI sends them through its notifier and `gh` adapters.

use crate::ports::Notification;

/// What a release notification says about a challenge. Only catalog facts,
/// never brief or guide text.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseFacts<'a> {
    /// The learner's unlock sequence number.
    pub week: u32,
    pub id: &'a str,
    pub title: &'a str,
    pub difficulty: i64,
    pub core_hours: Option<f64>,
    pub real_world_system: Option<&'a str>,
}

/// `Week <n>: <title>`, the notification and issue title.
pub fn release_title(week: u32, title: &str) -> String {
    format!("Week {week}: {title}")
}

fn hours(h: f64) -> String {
    if h.fract() == 0.0 {
        format!("{h:.0}")
    } else {
        format!("{h:.1}")
    }
}

/// `difficulty 3/5 · about 8 h of core work · real-world system: memcached`.
fn summary_line(f: &ReleaseFacts<'_>) -> String {
    let mut parts = vec![format!("difficulty {}/5", f.difficulty)];
    if let Some(h) = f.core_hours {
        parts.push(format!("about {} h of core work", hours(h)));
    }
    if let Some(sys) = f.real_world_system {
        parts.push(format!("real-world system: {sys}"));
    }
    parts.join(" · ")
}

/// The notification for a newly unlocked challenge.
pub fn release(f: &ReleaseFacts<'_>) -> Notification {
    Notification {
        title: release_title(f.week, f.title),
        body: format!(
            "{}\nRead the brief: handforge open {}",
            capitalize(&summary_line(f)),
            f.id
        ),
    }
}

/// A slot was held because `max_active` challenges are active.
pub fn held_at_limit(id: &str, title: &str, max_active: u32) -> Notification {
    Notification {
        title: "handforge: this week's release is waiting".to_string(),
        body: format!(
            "{title} (`{id}`) unlocks as soon as you complete or skip one of your {max_active} active challenges."
        ),
    }
}

/// A slot was held because the next challenge is not ready in the installed
/// content.
pub fn held_content_not_ready(id: &str) -> Notification {
    Notification {
        title: "handforge: this week's challenge is not ready yet".to_string(),
        body: format!(
            "`{id}` is not ready in the installed content. handforge installs new content on its own; `handforge update` checks now."
        ),
    }
}

/// A pause ended.
pub fn pause_ended(next: &str) -> Notification {
    Notification {
        title: "handforge: your pause is over".to_string(),
        body: format!("Weekly releases continue. {next}"),
    }
}

/// The sample of `handforge notify test`.
pub fn sample() -> Notification {
    release(&ReleaseFacts {
        week: 1,
        id: "example",
        title: "Build your own example (a test notification)",
        difficulty: 2,
        core_hours: Some(6.0),
        real_world_system: Some("an example"),
    })
}

/// The body of a release issue: catalog facts and the milestone checklist
/// (ids and titles from the manifest).
pub fn issue_body(f: &ReleaseFacts<'_>, milestones: &[(&str, &str, bool)]) -> String {
    let mut body = format!(
        "{}.\n\nRead the brief with `handforge open {}`; start with `handforge start {}`.\n\n### Milestones\n\n",
        capitalize(&summary_line(f)),
        f.id,
        f.id
    );
    for (id, title, core) in milestones {
        body.push_str(&format!(
            "- [ ] `{id}` {title}{}\n",
            if *core { "" } else { " (stretch)" }
        ));
    }
    body.push_str(
        "\nhandforge opened this issue and closes it when the challenge is completed. The work is done by hand: AI agents must not implement it.\n",
    );
    body
}

/// A link to `sha` in a repository: GitHub, GitLab and Codeberg style
/// `…/commit/<sha>` URLs, otherwise `<url> at <sha>`.
pub fn commit_link(repo_url: &str, sha: &str) -> String {
    let base = repo_url.trim_end_matches('/');
    let base = base.strip_suffix(".git").unwrap_or(base);
    let forge = [
        "https://github.com/",
        "https://gitlab.com/",
        "https://codeberg.org/",
    ]
    .iter()
    .any(|p| base.starts_with(p));
    if forge {
        format!("{base}/commit/{sha}")
    } else {
        format!("{base} at {sha}")
    }
}

/// The comment that closes a release issue on completion.
pub fn completed_comment(date: &str, commit: Option<String>, retro: &str) -> String {
    let mut c = format!("Completed on {date}.");
    if let Some(link) = commit {
        c.push_str(&format!(" Evaluated commit: {link}."));
    }
    c.push_str(&format!(" Retrospective: `{retro}`."));
    c
}

/// The comment that closes a release issue when the challenge is skipped.
pub fn skipped_comment(date: &str) -> String {
    format!("Skipped on {date}. `handforge unskip` makes it active again.")
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memcached() -> ReleaseFacts<'static> {
        ReleaseFacts {
            week: 3,
            id: "memcached-lite",
            title: "Build your own memcached",
            difficulty: 2,
            core_hours: Some(8.0),
            real_world_system: Some("memcached"),
        }
    }

    #[test]
    fn release_notification() {
        // Scenario: Release notification.
        let n = release(&memcached());
        assert_eq!(n.title, "Week 3: Build your own memcached");
        assert_eq!(
            n.body,
            "Difficulty 2/5 · about 8 h of core work · real-world system: memcached\nRead the brief: handforge open memcached-lite"
        );
        let mut f = memcached();
        f.core_hours = Some(7.5);
        f.real_world_system = None;
        assert!(
            release(&f)
                .body
                .starts_with("Difficulty 2/5 · about 7.5 h of core work\n")
        );
    }

    #[test]
    fn issue_text() {
        let body = issue_body(
            &memcached(),
            &[("m1", "Protocol", true), ("m4", "Slab allocator", false)],
        );
        assert!(body.contains("- [ ] `m1` Protocol\n"), "{body}");
        assert!(
            body.contains("- [ ] `m4` Slab allocator (stretch)\n"),
            "{body}"
        );
        assert!(body.contains("handforge open memcached-lite"));
        assert_eq!(
            commit_link("https://github.com/alice/handforge-http.git", "3f2a9c1"),
            "https://github.com/alice/handforge-http/commit/3f2a9c1"
        );
        assert_eq!(
            commit_link("https://git.example.com/a/b", "3f2a9c1"),
            "https://git.example.com/a/b at 3f2a9c1"
        );
        assert_eq!(
            completed_comment("2027-02-10", Some("L".into()), "journal/05-http-server.md"),
            "Completed on 2027-02-10. Evaluated commit: L. Retrospective: `journal/05-http-server.md`."
        );
    }
}
