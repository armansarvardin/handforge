//! Content lint: rule registry, findings and the track/challenge linter.
//!
//! Every rule has a stable id (documented under a heading of the same name in
//! `docs/authoring.md`) and a severity. Content-quality rules are downgraded to
//! warnings for `draft` challenges; manifest validity and the
//! implementation-free rule always stay errors.

pub mod code;
mod docs;
mod hints;
mod manifest;
mod track;

pub use docs::{BRIEF_SECTIONS, GUIDE_SUBSECTIONS, parse_milestone_heading};
pub use hints::{ReviewQuestion, hint_files, parse_hint_name, parse_review};
pub use manifest::{HARNESS_KINDS, LANGUAGES, is_kebab as is_kebab_id};

use std::fmt;
use std::path::{Path, PathBuf};

use handforge_core::model::Status;
use serde::Serialize;

use crate::load::{LoadedChallenge, LoadedTrack, load_track};

/// Finding severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        })
    }
}

/// One lint finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub severity: Severity,
    pub path: PathBuf,
    pub line: Option<usize>,
    pub message: String,
}

impl Finding {
    /// `rule path:line severity: message` (path made relative to `base` when possible).
    pub fn display(&self, base: &Path) -> String {
        let p = display_path(&self.path, base);
        match self.line {
            Some(l) => format!(
                "{} {}:{} {}: {}",
                self.rule, p, l, self.severity, self.message
            ),
            None => format!("{} {} {}: {}", self.rule, p, self.severity, self.message),
        }
    }
}

/// Shows `path` relative to `base` if it is inside it, without `./` components.
pub fn display_path(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    let clean: PathBuf = rel
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect();
    if clean.as_os_str().is_empty() {
        ".".to_string()
    } else {
        clean.display().to_string()
    }
}

/// How a rule's severity is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Always an error (manifest validity, implementation-free content, track structure).
    Validity,
    /// An error for `ready` challenges, a warning for `draft` (and `planned`).
    Quality,
    /// Always a warning.
    Advice,
}

/// A rule's registry entry.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub class: Class,
    pub summary: &'static str,
}

macro_rules! rules {
    ($($id:literal => $class:ident, $summary:literal;)*) => {
        /// Every lint rule, in documentation order.
        pub const RULES: &[Rule] = &[$(Rule { id: $id, class: Class::$class, summary: $summary }),*];
    };
}

rules! {
    "track/missing" => Validity, "The track root has no track.toml or it cannot be parsed.";
    "track/missing-challenge" => Validity, "track.toml lists a challenge id that no challenge directory declares.";
    "track/unreachable-challenge" => Advice, "A challenge directory exists whose id is not listed in track.toml.";
    "track/duplicate-entry" => Validity, "A challenge id is listed more than once in track.toml.";
    "track/first-difficulty" => Validity, "The first challenge of a track must have difficulty 1.";
    "track/difficulty-jump" => Validity, "A challenge's difficulty is more than one above the highest difficulty before it.";
    "track/unknown-prerequisite" => Validity, "A prerequisite names a challenge that is not in the track.";
    "track/prerequisite-order" => Validity, "A prerequisite appears later in the track than the challenge that needs it.";
    "track/arc-not-consecutive" => Validity, "Challenges that share an arc id are not consecutive in the track.";
    "track/arc-part-sequence" => Validity, "An arc's part numbers do not start at 1 and go up by one in track order.";
    "track/frontend-share" => Validity, "Frontend and fullstack challenges make up more than 10% of the track.";
    "topics/missing" => Validity, "The track has no topics.toml or it cannot be parsed.";
    "topics/duplicate" => Validity, "topics.toml defines the same topic id twice.";
    "topics/invalid-id" => Validity, "A topic id is not a lowercase hierarchical id such as `storage/lsm-tree`.";
    "manifest/invalid" => Validity, "challenge.toml cannot be parsed (syntax error, unknown field or wrong type).";
    "manifest/schema" => Validity, "challenge.toml declares a content schema this handforge does not support.";
    "manifest/invalid-id" => Validity, "The challenge id is not kebab-case.";
    "manifest/id-mismatch" => Validity, "The challenge directory name differs from the manifest id.";
    "manifest/duplicate-id" => Validity, "Two challenge directories declare the same id.";
    "manifest/difficulty-range" => Validity, "Difficulty must be between 1 and 5.";
    "manifest/unknown-topic" => Validity, "A topic id is not defined in the track's topics.toml.";
    "manifest/no-skill-area" => Validity, "The challenge declares no core skill area.";
    "manifest/unknown-harness" => Validity, "A check-harness kind is not one of cli, tcp, http, udp, browser or sim.";
    "manifest/arc-part" => Validity, "An arc part number must be 1 or more.";
    "manifest/missing-real-world-system" => Quality, "The manifest does not name the real production system it mirrors.";
    "manifest/missing-hours" => Quality, "The manifest does not estimate core and stretch hours.";
    "manifest/no-language" => Quality, "The manifest supports no language (build and run commands).";
    "manifest/unknown-language" => Validity, "A language is not one of rust or typescript.";
    "manifest/missing-dependency-policy" => Quality, "A supported language has no dependency policy (std-only or an allowlist).";
    "manifest/missing-oracle" => Quality, "The manifest declares no oracle that proves the checks passable.";
    "manifest/no-milestones" => Quality, "The challenge defines no milestones.";
    "manifest/no-core-milestone" => Quality, "At least one milestone must be core.";
    "manifest/stretch-before-core" => Validity, "All core milestones must come before any stretch milestone.";
    "manifest/duplicate-milestone" => Validity, "Two milestones share an id.";
    "manifest/missing-check-file" => Quality, "A milestone references a check file that does not exist.";
    "manifest/missing-bench-file" => Quality, "The manifest references a bench file that does not exist.";
    "checks/invalid" => Quality, "A check or bench file does not parse as the check DSL (docs/check-dsl.md).";
    "layout/missing-file" => Quality, "A required file or directory of the challenge package is missing.";
    "brief/missing-section" => Quality, "brief.md lacks a required second-level section.";
    "brief/section-order" => Quality, "brief.md sections are not in the required order.";
    "brief/production-examples" => Quality, "The In production section needs at least two real production examples.";
    "brief/production-source" => Quality, "A production example has no link to a public source.";
    "brief/topic-missing" => Quality, "Topics covered does not mention a topic declared in the manifest.";
    "brief/topic-extra" => Quality, "Topics covered mentions a topic that the manifest does not declare.";
    "brief/examples-count" => Quality, "The Examples section needs at least two `### Example` subsections.";
    "brief/example-code-block" => Quality, "An example needs a code block with exact input and output.";
    "brief/interview-subsections" => Quality, "Interview angle needs `### System design` and `### Algorithms and trade-offs`.";
    "brief/interview-questions" => Quality, "Interview angle needs at least three questions in total.";
    "brief/architecture-figure" => Quality, "The brief needs at least one architecture figure.";
    "guide/missing-milestone" => Quality, "guide.md lacks the `## Milestone <n>: <title>` section of a milestone.";
    "guide/milestone-order" => Quality, "guide.md milestone sections are not in milestone order.";
    "guide/missing-subsection" => Quality, "A milestone section lacks Concepts, Design sketch, Step by step, Pitfalls or Verify.";
    "guide/verify-command" => Quality, "A Verify subsection does not name the `handforge check` command for its milestone.";
    "guide/milestone-figure" => Quality, "A core milestone section has no figure.";
    "figure/broken-reference" => Quality, "A document references an image that does not exist.";
    "diagram/missing-render" => Quality, "A diagram source has no committed SVG render with the same base name.";
    "code/implementation" => Validity, "A code block or starter contains solution code instead of placeholders.";
    "code/unparseable" => Validity, "A Rust or TypeScript code block cannot be parsed.";
    "code/unsupported-language" => Validity, "A code block uses a programming language the linter cannot check.";
    "code/missing-language" => Quality, "A fenced code block has no language tag.";
    "hints/missing" => Quality, "A core milestone has no hint files.";
    "hints/too-many" => Validity, "A milestone has more than three hint files.";
    "hints/unknown-milestone" => Quality, "A hint file names a milestone that does not exist.";
    "hints/numbering" => Quality, "Hint files of a milestone are not numbered 1, 2, 3 without gaps.";
    "review/too-few-questions" => Quality, "review.md needs at least five questions.";
    "review/missing-answer" => Quality, "A review question has no `**Answer**` paragraph.";
}

/// Looks up a rule.
pub fn rule(id: &str) -> &'static Rule {
    RULES
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("unknown lint rule {id}"))
}

/// Severity of a rule for a challenge with the given status (`None` = track-level).
pub fn severity(id: &str, status: Option<Status>) -> Severity {
    match rule(id).class {
        Class::Validity => Severity::Error,
        Class::Advice => Severity::Warning,
        Class::Quality => match status {
            Some(Status::Ready) | None => Severity::Error,
            Some(Status::Draft) | Some(Status::Planned) => Severity::Warning,
        },
    }
}

/// Collects findings with severities.
#[derive(Debug, Default)]
pub struct Sink {
    pub findings: Vec<Finding>,
}

impl Sink {
    pub fn push(
        &mut self,
        id: &'static str,
        status: Option<Status>,
        path: &Path,
        line: Option<usize>,
        message: impl Into<String>,
    ) {
        self.findings.push(Finding {
            rule: rule(id).id,
            severity: severity(id, status),
            path: path.to_path_buf(),
            line,
            message: message.into(),
        });
    }
}

/// The result of linting a track.
#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// Ids of the challenges that were checked.
    pub checked: Vec<String>,
}

impl Report {
    pub fn errors(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .count()
    }

    /// Findings as the JSON array of `author lint --json`.
    pub fn to_json(&self, base: &Path) -> serde_json::Value {
        serde_json::Value::Array(
            self.findings
                .iter()
                .map(|f| {
                    serde_json::json!({
                        "rule": f.rule,
                        "severity": f.severity,
                        "path": display_path(&f.path, base),
                        "line": f.line,
                        "message": f.message,
                    })
                })
                .collect(),
        )
    }
}

/// Options for linting.
#[derive(Debug, Clone, Default)]
pub struct LintOptions {
    /// Lint every challenge as if its status were `ready` (used by `author gate`).
    pub as_ready: bool,
    /// Only lint these challenge ids (track-level rules still run).
    pub only: Option<Vec<String>>,
}

/// Lints a whole track rooted at `root` (the directory containing `track.toml`).
pub fn lint_track_dir(root: &Path, opts: &LintOptions) -> Report {
    let loaded = load_track(root);
    lint_loaded(&loaded, opts)
}

/// Lints an already loaded track.
pub fn lint_loaded(loaded: &LoadedTrack, opts: &LintOptions) -> Report {
    let mut sink = Sink::default();
    sink.findings.extend(loaded.findings.iter().cloned());
    track::lint_track(loaded, &mut sink);
    let mut checked = Vec::new();
    for ch in &loaded.challenges {
        if let Some(only) = &opts.only
            && !only.contains(&ch.manifest.id)
        {
            continue;
        }
        checked.push(ch.manifest.id.clone());
        lint_challenge(loaded, ch, opts, &mut sink);
    }
    let mut findings = sink.findings;
    if let Some(only) = &opts.only {
        // Keep track-level findings and findings inside the selected challenges.
        let dirs: Vec<&Path> = loaded
            .challenges
            .iter()
            .filter(|c| only.contains(&c.manifest.id))
            .map(|c| c.dir.as_path())
            .collect();
        findings.retain(|f| {
            f.path.starts_with(&loaded.root) && !f.path.starts_with(loaded.root.join("challenges"))
                || dirs.iter().any(|d| f.path.starts_with(d))
        });
    }
    findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then(a.line.cmp(&b.line))
            .then(a.rule.cmp(b.rule))
    });
    findings.dedup();
    Report { findings, checked }
}

fn lint_challenge(loaded: &LoadedTrack, ch: &LoadedChallenge, opts: &LintOptions, sink: &mut Sink) {
    let status = if opts.as_ready {
        Status::Ready
    } else {
        ch.manifest.status
    };
    manifest::lint_manifest(loaded, ch, status, sink);
    if status == Status::Planned {
        return;
    }
    manifest::lint_layout(ch, status, sink);
    docs::lint_docs(loaded, ch, status, sink);
    hints::lint_hints(ch, status, sink);
    hints::lint_review(ch, status, sink);
    code::lint_starters(ch, status, sink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_ids_are_unique_and_well_formed() {
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate rule id");
        for r in RULES {
            assert!(r.id.contains('/'), "{}", r.id);
            assert!(
                r.id.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '/' || c == '-'),
                "{}",
                r.id
            );
        }
    }

    #[test]
    fn every_rule_is_documented() {
        // docs/authoring.md must have a heading for each rule id.
        let doc = include_str!("../../../../docs/authoring.md");
        let missing: Vec<&str> = RULES
            .iter()
            .map(|r| r.id)
            .filter(|id| {
                !doc.lines()
                    .any(|l| l.trim_start_matches('#').trim() == format!("`{id}`"))
            })
            .collect();
        assert!(
            missing.is_empty(),
            "rules without a `### `rule-id`` heading in docs/authoring.md: {missing:?}"
        );
    }

    #[test]
    fn draft_downgrades_quality_rules_only() {
        assert_eq!(
            severity("brief/missing-section", Some(Status::Draft)),
            Severity::Warning
        );
        assert_eq!(
            severity("brief/missing-section", Some(Status::Ready)),
            Severity::Error
        );
        assert_eq!(
            severity("code/implementation", Some(Status::Draft)),
            Severity::Error
        );
        assert_eq!(
            severity("manifest/difficulty-range", Some(Status::Draft)),
            Severity::Error
        );
        assert_eq!(
            severity("track/unreachable-challenge", None),
            Severity::Warning
        );
    }
}
