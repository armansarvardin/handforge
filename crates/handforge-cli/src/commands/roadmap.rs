//! `handforge roadmap [--json]`: the whole track by tier, with each
//! challenge's status and projected release date.
//!
//! Only catalog data is shown (title, tier, difficulty, topics, real-world
//! system, status, date), never documents, so the roadmap spoils nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use anyhow::Result;
use handforge_core::events::HeldReason;
use handforge_core::model::Status;
use handforge_core::release::{self, NextRelease};
use jiff::Timestamp;
use serde::Serialize;

use crate::cli::{Global, RoadmapArgs};
use crate::session::Session;

#[derive(Debug, Serialize)]
struct Roadmap {
    track: String,
    title: String,
    content_version: String,
    tiers: Vec<TierRow>,
}

#[derive(Debug, Serialize)]
struct TierRow {
    id: String,
    title: String,
    challenges: Vec<Row>,
}

#[derive(Debug, Serialize)]
struct Row {
    id: String,
    week: usize,
    title: String,
    status: &'static str,
    difficulty: i64,
    topics: Vec<String>,
    real_world_system: Option<String>,
    /// When an upcoming, held or planned challenge is projected to unlock,
    /// assuming the learner keeps finishing on time.
    projected_at: Option<Timestamp>,
    /// The workspace directory of a started challenge.
    dir: Option<String>,
}

pub fn run(g: &Global, a: RoadmapArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let roadmap = build(&s)?;
    if a.json {
        println!("{}", serde_json::to_string_pretty(&roadmap)?);
    } else {
        print_text(&s, &roadmap);
    }
    Ok(ExitCode::SUCCESS)
}

fn build(s: &Session) -> Result<Roadmap> {
    let cfg = s.release_config()?;
    let entries = s.entries();
    let st = s.state();
    let progress = s.progress();
    let projected: BTreeMap<String, Timestamp> = release::projections(&cfg, &entries, &st, s.now)
        .into_iter()
        .map(|p| (p.challenge, p.at))
        .collect();
    let bonus: BTreeSet<String> = st.bonus(&entries).iter().map(|e| e.id.clone()).collect();
    let held = match release::next_release(&cfg, &entries, &st, s.now) {
        NextRelease::Held {
            reason: HeldReason::AtLimit,
            challenge,
        } => Some(challenge),
        _ => None,
    };

    let track = &s.content.track;
    let mut tiers: Vec<TierRow> = Vec::new();
    for (ch, tier) in track.ordered() {
        let m = &ch.manifest;
        let id = m.id.clone();
        let status = match progress.get(&id) {
            Some(c) if c.completed.is_some() => "completed",
            Some(c) if c.skipped => "skipped",
            Some(_) => "active",
            None if m.status != Status::Ready => "planned",
            None if held.as_deref() == Some(id.as_str()) => "held",
            None if bonus.contains(&id) => "bonus",
            None => "upcoming",
        };
        let projected_at = match status {
            "upcoming" | "held" | "planned" => projected.get(&id).copied(),
            _ => None,
        };
        let row = Row {
            week: track.week_of(&id).unwrap_or(0),
            title: m.title.clone(),
            status,
            difficulty: m.difficulty,
            topics: m.topics.clone(),
            real_world_system: m.real_world_system.clone(),
            projected_at,
            dir: progress
                .get(&id)
                .and_then(|c| c.started.as_ref().map(|st| st.dir.clone())),
            id,
        };
        match tiers.last_mut() {
            Some(t) if t.id == tier.id => t.challenges.push(row),
            _ => tiers.push(TierRow {
                id: tier.id.clone(),
                title: tier.title.clone(),
                challenges: vec![row],
            }),
        }
    }
    let (track_id, title) = match &track.track {
        Some(t) => (t.id.clone(), t.title.clone()),
        None => (s.ws.config.track.clone(), s.ws.config.track.clone()),
    };
    Ok(Roadmap {
        track: track_id,
        title,
        content_version: s.content.version.clone(),
        tiers,
    })
}

fn print_text(s: &Session, r: &Roadmap) {
    println!("{} (content {})", r.title, r.content_version);
    let id_width = r
        .tiers
        .iter()
        .flat_map(|t| &t.challenges)
        .map(|c| c.id.len())
        .max()
        .unwrap_or(0);
    for tier in &r.tiers {
        println!("\n{}", tier.title);
        for c in &tier.challenges {
            let when = match (c.status, c.projected_at) {
                ("held", _) => "held: unlocks when you finish an active challenge".to_string(),
                (_, Some(at)) => format!("projected {}", s.format_local(at)),
                ("bonus", None) => format!("`handforge next --bonus {}`", c.id),
                _ => String::new(),
            };
            println!(
                "  {:02}  {:<9}  {:<id_width$}  {}  {}{}",
                c.week,
                c.status,
                c.id,
                c.title,
                difficulty(c.difficulty),
                if when.is_empty() {
                    String::new()
                } else {
                    format!("  {when}")
                },
            );
            let mut about = Vec::new();
            if !c.topics.is_empty() {
                about.push(format!("topics: {}", c.topics.join(", ")));
            }
            if let Some(system) = &c.real_world_system {
                about.push(format!("in production: {system}"));
            }
            if !about.is_empty() {
                println!("      {:<9}  {:<id_width$}  {}", "", "", about.join(" · "));
            }
        }
    }
}

fn difficulty(d: i64) -> String {
    let d = usize::try_from(d.clamp(0, 5)).unwrap_or(0);
    format!("{}{}", "●".repeat(d), "○".repeat(5 - d))
}
