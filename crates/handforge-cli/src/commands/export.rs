//! `handforge export --json`: the learner's full derived progress as a
//! versioned JSON document, for backup or future syncing.

use std::process::ExitCode;

use anyhow::Result;
use handforge_core::progress::ChallengeProgress;
use serde_json::json;

use crate::cli::{ExportArgs, Global};
use crate::session::Session;

/// Bumped on incompatible changes to the export format.
pub const EXPORT_SCHEMA_VERSION: u32 = 1;

pub fn status_of(c: &ChallengeProgress) -> &'static str {
    if c.completed.is_some() {
        "completed"
    } else if c.skipped {
        "skipped"
    } else if c.started.is_some() {
        "started"
    } else {
        "unlocked"
    }
}

pub fn run(g: &Global, _a: ExportArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let p = s.progress();
    let challenges: Vec<serde_json::Value> = p
        .challenges
        .iter()
        .map(|c| {
            let mut v = serde_json::to_value(c).expect("progress serializes");
            v["title"] = s.content.title(&c.id).into();
            v["status"] = status_of(c).into();
            v["hints_used"] = c.hints_used().into();
            v
        })
        .collect();
    let (deck, _) = super::quiz::deck(&s, &p);
    let cards: Vec<serde_json::Value> = deck
        .cards
        .iter()
        .map(|((id, q), card)| {
            json!({
                "challenge": id,
                "question": q,
                "box": card.box_index + 1,
                "interval_days": card.interval_days(),
                "due": card.due.to_string(),
            })
        })
        .collect();
    let st = super::stats::compute(&s, &p);
    let doc = json!({
        "schema_version": EXPORT_SCHEMA_VERSION,
        "exported_at": s.now.to_string(),
        "handforge_version": env!("CARGO_PKG_VERSION"),
        "learner": {"id": s.ws.config.learner.id, "name": s.ws.config.learner.name},
        "track": s.ws.config.track,
        "content_version": s.content.version,
        "release": {
            "init_at": p.release.init_at.map(|t| t.to_string()),
            "timezone": s.ws.config.timezone,
        },
        "challenges": challenges,
        "stats": super::stats::to_json(&s, &st),
        "quiz": {"cards": cards, "grades": p.quiz},
    });
    println!("{}", serde_json::to_string_pretty(&doc)?);
    Ok(ExitCode::SUCCESS)
}
