//! Track-level rules: membership, gradual difficulty, prerequisites, arcs,
//! the systems-first mix and the topic taxonomy.

use std::collections::{BTreeMap, BTreeSet};

use super::Sink;
use crate::load::{LoadedTrack, line_of_key};

pub(super) fn lint_track(loaded: &LoadedTrack, sink: &mut Sink) {
    let track_path = loaded.root.join("track.toml");
    let topics_path = loaded.root.join("topics.toml");
    let track_text = std::fs::read_to_string(&track_path).unwrap_or_default();
    let topics_text = std::fs::read_to_string(&topics_path).unwrap_or_default();

    if let Some(topics) = &loaded.topics {
        let mut seen = BTreeSet::new();
        for t in &topics.topics {
            if !seen.insert(t.id.as_str()) {
                sink.push(
                    "topics/duplicate",
                    None,
                    &topics_path,
                    nth_line_with(&topics_text, &format!("\"{}\"", t.id), 2),
                    format!("topic id `{}` is defined more than once", t.id),
                );
            }
            if !is_topic_id(&t.id) {
                sink.push(
                    "topics/invalid-id",
                    None,
                    &topics_path,
                    nth_line_with(&topics_text, &format!("\"{}\"", t.id), 1),
                    format!(
                        "topic id `{}` must look like `area/name` (lowercase, digits and `-`)",
                        t.id
                    ),
                );
            }
        }
    }

    let Some(track) = &loaded.track else {
        return;
    };
    let ordered = track.ordered_ids();
    let mut seen = BTreeSet::new();
    for (id, tier) in &ordered {
        if !seen.insert(*id) {
            sink.push(
                "track/duplicate-entry",
                None,
                &track_path,
                None,
                format!(
                    "challenge `{id}` is listed more than once (again in tier `{}`)",
                    tier.title
                ),
            );
        }
        if loaded.get(id).is_none() {
            sink.push(
                "track/missing-challenge",
                None,
                &track_path,
                nth_line_with(&track_text, &format!("\"{id}\""), 1),
                format!(
                    "challenge `{id}` in tier `{}` has no challenge directory (expected challenges/{id}/challenge.toml)",
                    tier.title
                ),
            );
        }
    }
    for ch in &loaded.challenges {
        if !seen.contains(ch.manifest.id.as_str()) {
            sink.push(
                "track/unreachable-challenge",
                None,
                &ch.manifest_path(),
                ch.line_of("id"),
                format!(
                    "challenge `{}` is not listed in track.toml, so it can never be released",
                    ch.manifest.id
                ),
            );
        }
    }

    let chs = loaded.ordered();
    // Gradual difficulty.
    let mut max_so_far: Option<i64> = None;
    for (i, (ch, _)) in chs.iter().enumerate() {
        let d = ch.manifest.difficulty;
        if i == 0 && d != 1 {
            sink.push(
                "track/first-difficulty",
                None,
                &ch.manifest_path(),
                ch.line_of("difficulty"),
                format!(
                    "the first challenge `{}` must have difficulty 1, found {d}",
                    ch.manifest.id
                ),
            );
        }
        if let Some(max) = max_so_far
            && d > max + 1
        {
            sink.push(
                "track/difficulty-jump",
                None,
                &ch.manifest_path(),
                ch.line_of("difficulty"),
                format!(
                    "challenge `{}` (position {}) has difficulty {d}, more than one above the highest difficulty so far ({max})",
                    ch.manifest.id,
                    i + 1
                ),
            );
        }
        max_so_far = Some(max_so_far.map_or(d, |m| m.max(d)));
    }

    // Prerequisites.
    let pos: BTreeMap<&str, usize> = ordered
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    for (ch, _) in &chs {
        let me = pos[ch.manifest.id.as_str()];
        for p in &ch.manifest.prerequisites {
            match pos.get(p.as_str()) {
                None => sink.push(
                    "track/unknown-prerequisite",
                    None,
                    &ch.manifest_path(),
                    ch.line_of("prerequisites"),
                    format!("`{}` lists unknown prerequisite `{p}`", ch.manifest.id),
                ),
                Some(&pp) if pp >= me => sink.push(
                    "track/prerequisite-order",
                    None,
                    &ch.manifest_path(),
                    ch.line_of("prerequisites"),
                    format!(
                        "`{}` lists prerequisite `{p}`, but `{p}` appears after `{}` in the track",
                        ch.manifest.id, ch.manifest.id
                    ),
                ),
                _ => {}
            }
        }
    }

    // Arcs: consecutive, parts 1..n in order.
    let mut arcs: BTreeMap<&str, Vec<(usize, u32)>> = BTreeMap::new();
    for (i, (ch, _)) in chs.iter().enumerate() {
        if let Some(a) = &ch.manifest.arc {
            arcs.entry(a.id.as_str()).or_default().push((i, a.part));
        }
    }
    for (arc, parts) in &arcs {
        let consecutive = parts.windows(2).all(|w| w[1].0 == w[0].0 + 1);
        if !consecutive {
            sink.push(
                "track/arc-not-consecutive",
                None,
                &track_path,
                None,
                format!("arc `{arc}` must be consecutive in the track, but other challenges appear between its parts"),
            );
        }
        let seq: Vec<u32> = parts.iter().map(|p| p.1).collect();
        let expected: Vec<u32> = (1..=seq.len() as u32).collect();
        if seq != expected {
            sink.push(
                "track/arc-part-sequence",
                None,
                &track_path,
                None,
                format!(
                    "arc `{arc}` parts appear in the order {:?}; they must be {:?}",
                    seq, expected
                ),
            );
        }
    }

    // Systems-first mix.
    if !chs.is_empty() {
        let frontend = chs.iter().filter(|(c, _)| c.manifest.is_frontend()).count();
        let share = frontend as f64 * 100.0 / chs.len() as f64;
        if share > 10.0 {
            sink.push(
                "track/frontend-share",
                None,
                &track_path,
                line_of_key(&track_text, "id"),
                format!(
                    "the frontend share of {share:.1}% ({frontend} of {} challenges are frontend or fullstack) exceeds the 10% limit",
                    chs.len()
                ),
            );
        }
    }
}

fn is_topic_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('/').collect();
    parts.len() >= 2 && parts.iter().all(|p| super::manifest::is_kebab(p))
}

fn nth_line_with(text: &str, needle: &str, n: usize) -> Option<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.contains(needle))
        .nth(n.saturating_sub(1))
        .map(|(i, _)| i + 1)
}
