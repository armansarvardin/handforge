//! `handforge status [--json]` (also the default command).
//!
//! A first version: the full dashboard (verified milestones, evaluations,
//! quiz, streaks and the other warnings) arrives with the learning-progress
//! work. Guard state comes from `guard::integrity`.

use std::process::ExitCode;

use anyhow::Result;
use handforge_core::release::{self, NextRelease};
use serde_json::json;

use crate::cli::{Global, StatusArgs};
use crate::session::Session;

pub fn run(g: &Global, a: StatusArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let p = s.progress();
    let cfg = s.release_config()?;
    let entries = s.entries();
    let st = s.state();
    let next = release::next_release(&cfg, &entries, &st, s.now);
    let guard = crate::guard::integrity(&s.ws, &p);

    if a.json {
        let active: Vec<_> = p
            .active()
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "title": s.content.title(&c.id),
                    "seq": c.seq,
                    "unlocked_at": c.unlocked_at.to_string(),
                    "dir": c.started.as_ref().map(|st| st.dir.clone()),
                    "language": c.started.as_ref().map(|st| st.language.clone()),
                    "local_passes": c.local_passes,
                    "verified_passes": c.verified_passes,
                    "repo": c.repo.as_ref().map(|r| json!({"url": r.url, "path": r.path.clone().unwrap_or_else(|| ".".into())})),
                    "latest_evaluation": c.evaluations.last().map(|e| json!({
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
        let next_json = match &next {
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
        };
        let out = json!({
            "workspace": s.ws.root.display().to_string(),
            "track": s.ws.config.track,
            "content_version": s.content.version,
            "active": active,
            "next_release": next_json,
            "current_challenge": s.current_challenge(),
            "guard": guard,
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
    if let Some(w) = guard.warning() {
        println!("WARN     {w}");
    }
    let active = p.active();
    if active.is_empty() {
        println!("ACTIVE   none");
    }
    for c in active {
        let core = s.content.get(&c.id).map_or(0, |ch| {
            ch.manifest.milestones.iter().filter(|m| m.core).count()
        });
        let state = match &c.started {
            Some(st) => format!(
                "{} · {}/{core} core milestones passed locally, {} verified",
                st.dir,
                c.local_passes.len(),
                c.verified_passes.len()
            ),
            None => format!("not started → `handforge start {}`", c.id),
        };
        println!(
            "ACTIVE   {:02} {}  {}  unlocked {}  {state}",
            c.seq,
            c.id,
            s.content.title(&c.id),
            s.format_local(c.unlocked_at)
        );
    }
    println!("{}", super::schedule::describe_next(&s)?);
    for c in p.active() {
        if let (Some(st), Some(ch)) = (&c.started, s.content.get(&c.id))
            && super::start::docs_outdated(ch, &s.ws.root.join(&st.dir))
        {
            println!(
                "NOTE     updated documents for `{}` are available: `handforge start {} --refresh-docs` (your code is not touched)",
                c.id, c.id
            );
        }
    }
    if let Some(cur) = s.current_challenge() {
        println!("here: `{cur}`");
    }
    Ok(ExitCode::SUCCESS)
}
