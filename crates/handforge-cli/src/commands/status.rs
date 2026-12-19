//! `handforge status [--json]` (also the default command): active challenges
//! with local and verified milestones and hints, each one's public
//! repository and latest evaluation, the next release or why it is held,
//! quiz questions due, the weekly streak, the guard state, and warnings
//! (guard files, no repository, a low ready-content buffer, newer documents).

use std::collections::BTreeSet;
use std::process::ExitCode;

use anyhow::Result;
use handforge_core::model::Status;
use handforge_core::progress::{self, ChallengeProgress, Progress};
use handforge_core::release::{self, NextRelease};
use serde_json::json;

use crate::cli::{Global, StatusArgs};
use crate::session::Session;

/// Warn when fewer ready challenges than this remain ahead.
pub const BUFFER_MIN: usize = 3;

/// Ready challenges after the furthest unlocked one in track order, whether
/// the catalog has challenges after it that are not ready yet, and its id.
fn buffer(s: &Session, p: &Progress) -> (usize, bool, Option<String>) {
    let order = s.content.track.order();
    let unlocked: BTreeSet<&str> = p.challenges.iter().map(|c| c.id.as_str()).collect();
    let Some(pos) = order.iter().rposition(|id| unlocked.contains(id.as_str())) else {
        return (usize::MAX, false, None);
    };
    let ahead: Vec<&String> = order[pos + 1..]
        .iter()
        .filter(|id| !unlocked.contains(id.as_str()))
        .collect();
    let ready = ahead
        .iter()
        .filter(|id| s.content.track.status_of(id) == Some(Status::Ready))
        .count();
    (ready, ahead.len() > ready, Some(order[pos].clone()))
}

/// Milestones passed (locally or verified) and the total.
fn milestones(s: &Session, c: &ChallengeProgress) -> (usize, usize) {
    let total = s
        .content
        .get(&c.id)
        .map_or(0, |ch| ch.manifest.milestones.len());
    let passed = c.local_passes.union(&c.verified_passes).count();
    (passed, total)
}

/// Every warning the dashboard shows, in order.
pub fn warnings(s: &Session, p: &Progress) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(w) = crate::guard::integrity(&s.ws, p).warning() {
        out.push(w);
    }
    for c in p.active() {
        if c.started.is_some() && c.repo.is_none() {
            out.push(format!(
                "`{}` cannot be submitted until a public repository is linked: `handforge repo link <url>` or `handforge repo create`",
                c.id
            ));
        }
    }
    let (ready, more, last) = buffer(s, p);
    if ready < BUFFER_MIN && more {
        out.push(format!(
            "fewer than three ready challenges remain after `{}` in the installed content ({ready} ready); run `handforge update`",
            last.unwrap_or_default()
        ));
    }
    out
}

/// Notes about newer documents for started challenges.
fn notes(s: &Session, p: &Progress) -> Vec<String> {
    p.active()
        .iter()
        .filter_map(|c| {
            let (st, ch) = (c.started.as_ref()?, s.content.get(&c.id)?);
            super::start::docs_outdated(ch, &s.ws.root.join(&st.dir)).then(|| {
                format!(
                    "updated documents for `{}` are available: `handforge start {} --refresh-docs` (your code is not touched)",
                    c.id, c.id
                )
            })
        })
        .collect()
}

fn next_json(next: &NextRelease) -> serde_json::Value {
    match next {
        NextRelease::At { at, challenge } => {
            json!({"state": "scheduled", "at": at.to_string(), "challenge": challenge})
        }
        NextRelease::AfterEarly { at, challenge } => {
            json!({"state": "after-early", "at": at.to_string(), "challenge": challenge})
        }
        NextRelease::Held { reason, challenge } => {
            json!({"state": "held", "reason": reason, "challenge": challenge})
        }
        NextRelease::Paused { until } => {
            json!({"state": "paused", "until": until.map(|u| u.to_string())})
        }
        NextRelease::TrackComplete => json!({"state": "track-complete"}),
        NextRelease::Unknown => json!({"state": "unknown"}),
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

pub fn run(g: &Global, a: StatusArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let p = s.progress();
    let cfg = s.release_config()?;
    let next = release::next_release(&cfg, &s.entries(), &s.state(), s.now);
    let guard = crate::guard::integrity(&s.ws, &p);
    let (deck, _) = super::quiz::deck(&s, &p);
    let quiz_due = deck.due(s.now).len();
    let quiz_next = deck.next_due(s.now);
    let (streak, longest) = progress::streaks(&p, s.now);
    let warnings = warnings(&s, &p);
    let notes = notes(&s, &p);
    let track_complete = matches!(next, NextRelease::TrackComplete) && p.active().is_empty();
    let completed = p
        .challenges
        .iter()
        .filter(|c| c.completed.is_some())
        .count();
    let skipped = p.challenges.iter().filter(|c| c.skipped).count();

    if a.json {
        let active: Vec<_> = p
            .active()
            .iter()
            .map(|c| {
                let (passed, total) = milestones(&s, c);
                json!({
                    "id": c.id,
                    "title": s.content.title(&c.id),
                    "seq": c.seq,
                    "unlocked_at": c.unlocked_at.to_string(),
                    "dir": c.started.as_ref().map(|st| st.dir.clone()),
                    "language": c.started.as_ref().map(|st| st.language.clone()),
                    "milestones": {"passed": passed, "total": total},
                    "local_passes": c.local_passes,
                    "verified_passes": c.verified_passes,
                    "hints_used": c.hints_used(),
                    "repo": c.repo.as_ref().map(|r| json!({"url": r.url, "path": r.path.clone().unwrap_or_else(|| ".".into())})),
                    "latest_evaluation": c.latest_evaluation().map(|e| json!({
                        "at": e.at.to_string(),
                        "commit": e.commit,
                        "verdict": e.verdict.as_str(),
                    })),
                    "docs_outdated": match (&c.started, s.content.get(&c.id)) {
                        (Some(st), Some(ch)) => super::start::docs_outdated(ch, &s.ws.root.join(&st.dir)),
                        _ => false,
                    },
                })
            })
            .collect();
        let out = json!({
            "workspace": s.ws.root.display().to_string(),
            "track": s.ws.config.track,
            "content_version": s.content.version,
            "active": active,
            "next_release": next_json(&next),
            "track_complete": track_complete.then(|| json!({"completed": completed, "skipped": skipped})),
            "quiz": {"due": quiz_due, "next_due": quiz_next.map(|t| t.to_string())},
            "streak": {"current": streak, "longest": longest},
            "current_challenge": s.current_challenge(),
            "guard": guard,
            "warnings": warnings,
            "notes": notes,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(ExitCode::SUCCESS);
    }

    println!(
        "handforge · track {} · content {} · {}",
        s.ws.config.track,
        s.content.version,
        guard.status_line()
    );
    let active = p.active();
    if active.is_empty() && !track_complete {
        println!("ACTIVE   none");
    }
    for c in &active {
        println!(
            "ACTIVE   {:02} {}  {}  unlocked {}",
            c.seq,
            c.id,
            s.content.title(&c.id),
            s.format_local(c.unlocked_at)
        );
        let Some(st) = &c.started else {
            println!("         not started → `handforge start {}`", c.id);
            continue;
        };
        let (passed, total) = milestones(&s, c);
        let hints = c.hints_used();
        println!(
            "         {} · {passed}/{total} milestones ({} local, {} verified) · {hints} hint{}",
            st.dir,
            c.local_passes.len(),
            c.verified_passes.len(),
            if hints == 1 { "" } else { "s" }
        );
        match (&c.repo, c.latest_evaluation()) {
            (Some(r), Some(e)) => println!(
                "         {} · last submit {} {}",
                r.url,
                short(&e.commit),
                e.verdict.as_str()
            ),
            (Some(r), None) => println!("         {} · not submitted yet", r.url),
            (None, _) => {}
        }
    }
    if track_complete {
        let st = super::stats::compute(&s, &p);
        println!(
            "DONE     track complete · {completed} completed, {skipped} skipped · on time {} · longest streak {} · `handforge stats`",
            super::stats::percent(st.on_time_rate),
            st.longest_streak
        );
    } else {
        let d = super::schedule::describe_next(&s)?;
        println!(
            "NEXT     {}",
            d.strip_prefix("next release: ").unwrap_or(&d)
        );
    }
    if quiz_due > 0 {
        println!(
            "QUIZ     {quiz_due} question{} due → `handforge quiz`",
            if quiz_due == 1 { "" } else { "s" }
        );
    } else if let Some(t) = quiz_next {
        println!("QUIZ     none due · next {}", s.format_local(t));
    }
    println!(
        "STREAK   {streak} week{} · longest {longest}",
        if streak == 1 { "" } else { "s" }
    );
    for w in &warnings {
        println!("WARN     {w}");
    }
    for n in &notes {
        println!("NOTE     {n}");
    }
    if let Some(cur) = s.current_challenge() {
        println!("here: `{cur}`");
    }
    Ok(ExitCode::SUCCESS)
}
