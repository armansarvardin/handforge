//! `handforge stats [--json]`: completions, on-time rate, streaks, hints,
//! hand-written and verifiable completions, topic coverage by skill area and
//! difficulty over time.

use std::collections::BTreeMap;
use std::process::ExitCode;

use anyhow::Result;
use handforge_core::progress::{self, ChallengeFacts, Progress, Stats};
use serde_json::json;

use crate::cli::{Global, StatsArgs};
use crate::session::Session;

/// Statistics over `p`, with facts from the installed content.
pub fn compute(s: &Session, p: &Progress) -> Stats {
    let facts: BTreeMap<String, ChallengeFacts> = p
        .challenges
        .iter()
        .filter_map(|c| {
            let m = &s.content.get(&c.id)?.manifest;
            Some((
                c.id.clone(),
                ChallengeFacts {
                    difficulty: m.difficulty,
                    topics: m.topics.clone(),
                },
            ))
        })
        .collect();
    progress::stats(p, s.now, &facts, s.content.track.topics.as_ref())
}

/// `75%`, or `–` without completions.
pub fn percent(rate: Option<f64>) -> String {
    rate.map_or_else(|| "–".to_string(), |r| format!("{:.0}%", r * 100.0))
}

pub fn to_json(s: &Session, st: &Stats) -> serde_json::Value {
    json!({
        "completed": st.completed,
        "skipped": st.skipped,
        "on_time": st.on_time,
        "on_time_rate": st.on_time_rate,
        "streak": {"current": st.current_streak, "longest": st.longest_streak},
        "hints_used": st.hints_used,
        "hand_written": st.hand_written,
        "generated_code": st.generated_code,
        "hand_written_streak": st.hand_written_streak,
        "verifiable": st.verifiable,
        "unverifiable": st.unverifiable,
        "coverage": st.coverage.iter().map(|c| json!({
            "skill_area": c.area.as_str(),
            "covered": c.covered,
            "total": c.total,
        })).collect::<Vec<_>>(),
        "difficulty_over_time": st.difficulty_over_time.iter().map(|(at, id, d)| json!({
            "completed_at": at.to_string(),
            "challenge": id,
            "title": s.content.title(id),
            "difficulty": d,
        })).collect::<Vec<_>>(),
    })
}

pub fn run(g: &Global, a: StatsArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let p = s.progress();
    let st = compute(&s, &p);
    if a.json {
        println!("{}", serde_json::to_string_pretty(&to_json(&s, &st))?);
        return Ok(ExitCode::SUCCESS);
    }
    println!("completed       {}", st.completed);
    println!(
        "  hand-written  {} (streak {})",
        st.hand_written, st.hand_written_streak
    );
    println!(
        "  generated     {} (reported `generated-code`)",
        st.generated_code
    );
    println!(
        "  verifiable    {} · unverifiable {}",
        st.verifiable, st.unverifiable
    );
    println!("skipped         {}", st.skipped);
    println!(
        "on time         {} ({} of {} within seven days of unlock)",
        percent(st.on_time_rate),
        st.on_time,
        st.completed
    );
    println!(
        "weekly streak   {} (longest {})",
        st.current_streak, st.longest_streak
    );
    println!("hints used      {}", st.hints_used);
    if !st.coverage.is_empty() {
        println!("topic coverage");
        for c in &st.coverage {
            println!("  {:<32} {}/{} topics", c.area.as_str(), c.covered, c.total);
        }
    }
    if !st.difficulty_over_time.is_empty() {
        println!("difficulty over time");
        for (at, id, d) in &st.difficulty_over_time {
            println!(
                "  {}  {:<5} {} (`{id}`)",
                s.format_local(*at),
                "★".repeat((*d).clamp(0, 5) as usize),
                s.content.title(id)
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
