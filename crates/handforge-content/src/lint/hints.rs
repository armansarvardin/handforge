//! Hint and review-question rules.

use std::collections::BTreeMap;

use handforge_core::model::Status;

use super::Sink;
use crate::load::LoadedChallenge;
use crate::mdscan::{Doc, ItemKind};

/// Hint files present for a challenge: `milestone → sorted hint numbers`.
pub fn hint_files(ch: &LoadedChallenge) -> BTreeMap<String, Vec<u32>> {
    let mut out: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(ch.dir.join("hints")) else {
        return out;
    };
    for e in rd.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some((m, n)) = parse_hint_name(&name) {
            out.entry(m.to_string()).or_default().push(n);
        }
    }
    for v in out.values_mut() {
        v.sort_unstable();
    }
    out
}

/// Parses `m2-1.md` → (`m2`, 1).
pub fn parse_hint_name(name: &str) -> Option<(&str, u32)> {
    let stem = name.strip_suffix(".md")?;
    let (m, n) = stem.rsplit_once('-')?;
    Some((m, n.parse().ok()?))
}

pub(super) fn lint_hints(ch: &LoadedChallenge, status: Status, sink: &mut Sink) {
    let st = Some(status);
    let files = hint_files(ch);
    let dir = ch.dir.join("hints");
    for ms in &ch.manifest.milestones {
        let nums = files.get(&ms.id).cloned().unwrap_or_default();
        if ms.core && nums.is_empty() {
            sink.push(
                "hints/missing",
                st,
                &dir,
                None,
                format!(
                    "core milestone `{}` has no hints; add hints/{}-1.md (1–3 hints)",
                    ms.id, ms.id
                ),
            );
        }
        if nums.len() > 3 {
            sink.push(
                "hints/too-many",
                st,
                &dir,
                None,
                format!(
                    "milestone `{}` has {} hints; at most three hints are allowed per milestone",
                    ms.id,
                    nums.len()
                ),
            );
        }
        let expected: Vec<u32> = (1..=nums.len() as u32).collect();
        if !nums.is_empty() && nums != expected {
            sink.push(
                "hints/numbering",
                st,
                &dir,
                None,
                format!(
                    "hints of `{}` are numbered {:?}; number them {:?}",
                    ms.id, nums, expected
                ),
            );
        }
    }
    for m in files.keys() {
        if ch.manifest.milestone(m).is_none() {
            sink.push(
                "hints/unknown-milestone",
                st,
                &dir,
                None,
                format!("hint files name milestone `{m}`, which the manifest does not define"),
            );
        }
    }
}

/// One review question with its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewQuestion {
    pub number: u32,
    pub question: String,
    pub answer: Option<String>,
    pub line: usize,
}

/// Parses `review.md`: `### Q<n>` headings (the rest of the heading or the
/// first paragraph is the question), each with an `**Answer**` paragraph.
pub fn parse_review(text: &str) -> Vec<ReviewQuestion> {
    let doc = Doc::parse(text);
    let mut out = Vec::new();
    for sec in doc.sections(3) {
        let Some(rest) = sec.title.strip_prefix('Q') else {
            continue;
        };
        let num_part: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let Ok(number) = num_part.parse::<u32>() else {
            continue;
        };
        let heading_rest = rest[num_part.len()..]
            .trim_start_matches([':', '.', ' ', '—', '-'])
            .trim();
        let paragraphs: Vec<&str> = sec
            .items
            .iter()
            .filter(|i| !i.inline || matches!(i.kind, ItemKind::Paragraph { .. }))
            .filter_map(|i| match &i.kind {
                ItemKind::Paragraph { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let answer_idx = paragraphs
            .iter()
            .position(|p| p.trim_start().starts_with("Answer"));
        let question = if heading_rest.is_empty() {
            paragraphs
                .first()
                .filter(|_| answer_idx != Some(0))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        } else {
            heading_rest.to_string()
        };
        let has_strong_answer = sec
            .items
            .iter()
            .any(|i| matches!(&i.kind, ItemKind::Strong { text } if text.trim().trim_end_matches(':') == "Answer"));
        let answer = answer_idx.filter(|_| has_strong_answer).map(|i| {
            let mut a = paragraphs[i]
                .trim_start()
                .trim_start_matches("Answer")
                .trim_start_matches([':', ' '])
                .trim()
                .to_string();
            for p in &paragraphs[i + 1..] {
                a.push_str("\n\n");
                a.push_str(p.trim());
            }
            a
        });
        out.push(ReviewQuestion {
            number,
            question,
            answer,
            line: sec.line,
        });
    }
    out
}

pub(super) fn lint_review(ch: &LoadedChallenge, status: Status, sink: &mut Sink) {
    let st = Some(status);
    let Some(text) = ch.read("review.md") else {
        return;
    };
    let path = ch.dir.join("review.md");
    let qs = parse_review(&text);
    if qs.len() < 5 {
        sink.push(
            "review/too-few-questions",
            st,
            &path,
            None,
            format!(
                "review.md has {} question(s); at least five review questions are required",
                qs.len()
            ),
        );
    }
    for q in &qs {
        if q.answer.as_deref().is_none_or(str::is_empty) {
            sink.push(
                "review/missing-answer",
                st,
                &path,
                Some(q.line),
                format!("Q{} has no `**Answer**` paragraph", q.number),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_names() {
        assert_eq!(parse_hint_name("m2-1.md"), Some(("m2", 1)));
        assert_eq!(parse_hint_name("m10-3.md"), Some(("m10", 3)));
        assert_eq!(parse_hint_name("notes.md"), None);
    }

    #[test]
    fn review_parsing() {
        let text = "# Review\n\n### Q1: Why is the sky blue?\n\nSome context.\n\n**Answer:** Rayleigh scattering.\n\nMore detail.\n\n### Q2\n\nWhat is TCP?\n\n**Answer** A transport protocol.\n\n### Q3: No answer here?\n\nNothing.\n";
        let qs = parse_review(text);
        assert_eq!(qs.len(), 3);
        assert_eq!(qs[0].question, "Why is the sky blue?");
        assert_eq!(
            qs[0].answer.as_deref(),
            Some("Rayleigh scattering.\n\nMore detail.")
        );
        assert_eq!(qs[1].question, "What is TCP?");
        assert_eq!(qs[1].answer.as_deref(), Some("A transport protocol."));
        assert!(qs[2].answer.is_none());
        assert_eq!(qs[2].line, 17);
    }
}
