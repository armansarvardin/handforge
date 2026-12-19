//! The versioned progress event schema and its JSONL codec.
//!
//! One event per line:
//! `{"v":1,"id":"01JH…","ts":"2027-01-02T10:00:00Z","learner":"lrn_…","type":"…", …payload}`.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The event schema version written by this build.
pub const EVENT_SCHEMA: u32 = 1;

/// A recorded event: the envelope plus a typed payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub v: u32,
    /// A ULID, used to deduplicate events merged from several machines.
    pub id: String,
    /// When the event was written (UTC).
    pub ts: Timestamp,
    /// The learner id from `handforge.toml`.
    pub learner: String,
    pub kind: EventKind,
}

/// Why a challenge was unlocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnlockReason {
    Init,
    Slot,
    Held,
    Early,
    Bonus,
}

/// The outcome recorded for each processed release slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotOutcome {
    Unlocked,
    Held,
    Forfeited,
    Paused,
    ConsumedByEarly,
    TrackComplete,
}

/// Why a release is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldReason {
    AtLimit,
    ContentNotReady,
}

/// Where a milestone pass came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassSource {
    Local,
}

/// The learner's own report of AI use, recorded at completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiUse {
    None,
    ExplanationsOnly,
    GeneratedCode,
}

impl AiUse {
    pub const ALLOWED: &'static [&'static str] = &["none", "explanations-only", "generated-code"];

    pub fn parse(s: &str) -> Option<AiUse> {
        match s {
            "none" => Some(AiUse::None),
            "explanations-only" => Some(AiUse::ExplanationsOnly),
            "generated-code" => Some(AiUse::GeneratedCode),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AiUse::None => "none",
            AiUse::ExplanationsOnly => "explanations-only",
            AiUse::GeneratedCode => "generated-code",
        }
    }

    pub fn hand_written(self) -> bool {
        self != AiUse::GeneratedCode
    }
}

/// The overall result of an evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Every core milestone passed.
    Pass,
    /// The build succeeded but at least one core milestone failed.
    #[serde(alias = "partial")]
    Incomplete,
    /// The build failed or timed out.
    BuildFailed,
    /// The dependency policy was violated.
    PolicyViolation,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Incomplete => "incomplete",
            Verdict::BuildFailed => "build_failed",
            Verdict::PolicyViolation => "policy_violation",
        }
    }
}

/// Outcome of re-verifying a completed challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationOutcome {
    Pass,
    Regressed,
    Unreachable,
}

/// Per-milestone result of an evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneOutcome {
    pub milestone: String,
    pub core: bool,
    pub passed: bool,
    pub cases_passed: u32,
    pub cases_total: u32,
}

/// Per-workload benchmark result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchOutcome {
    pub workload: String,
    pub passed: bool,
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
}

/// The typed payload of an event. Serialized with a `type` tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    WorkspaceInitialized {
        at: Timestamp,
        track: String,
    },
    ChallengeUnlocked {
        challenge: String,
        at: Timestamp,
        reason: UnlockReason,
    },
    ReleaseProcessed {
        slot: Timestamp,
        outcome: SlotOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        challenge: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<HeldReason>,
    },
    ChallengeStarted {
        challenge: String,
        /// Directory relative to the workspace, e.g. `challenges/01-jq-lite`.
        dir: String,
        language: String,
    },
    MilestonePassed {
        challenge: String,
        milestone: String,
        content_version: String,
        source: PassSource,
    },
    HintRevealed {
        challenge: String,
        milestone: String,
        hint: u32,
    },
    ChallengeCompleted {
        challenge: String,
        ai_use: AiUse,
        pledge: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    ChallengeSkipped {
        challenge: String,
    },
    ChallengeUnskipped {
        challenge: String,
    },
    EarlyUnlockRequested {
        challenge: String,
    },
    Paused {
        from: Timestamp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Timestamp>,
    },
    Resumed {
        at: Timestamp,
    },
    QuizGraded {
        challenge: String,
        question: u32,
        remembered: bool,
    },
    NotificationSent {
        channel: String,
        #[serde(rename = "ref")]
        reference: String,
    },
    IssueOpened {
        challenge: String,
        repo: String,
        number: u64,
        url: String,
    },
    IssueClosed {
        challenge: String,
        repo: String,
        number: u64,
    },
    RepoLinked {
        challenge: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    EvaluationRecorded {
        challenge: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        commit: String,
        content_version: String,
        milestones: Vec<MilestoneOutcome>,
        #[serde(default)]
        bench: Vec<BenchOutcome>,
        verdict: Verdict,
    },
    VerificationRecorded {
        challenge: String,
        url: String,
        commit: String,
        content_version: String,
        outcome: VerificationOutcome,
        #[serde(default)]
        milestones: Vec<MilestoneOutcome>,
    },
}

/// Every `type` tag this build understands.
pub const KNOWN_TYPES: &[&str] = &[
    "workspace_initialized",
    "challenge_unlocked",
    "release_processed",
    "challenge_started",
    "milestone_passed",
    "hint_revealed",
    "challenge_completed",
    "challenge_skipped",
    "challenge_unskipped",
    "early_unlock_requested",
    "paused",
    "resumed",
    "quiz_graded",
    "notification_sent",
    "issue_opened",
    "issue_closed",
    "repo_linked",
    "evaluation_recorded",
    "verification_recorded",
];

impl EventKind {
    /// The `type` tag of this payload.
    pub fn type_name(&self) -> &'static str {
        match self {
            EventKind::WorkspaceInitialized { .. } => "workspace_initialized",
            EventKind::ChallengeUnlocked { .. } => "challenge_unlocked",
            EventKind::ReleaseProcessed { .. } => "release_processed",
            EventKind::ChallengeStarted { .. } => "challenge_started",
            EventKind::MilestonePassed { .. } => "milestone_passed",
            EventKind::HintRevealed { .. } => "hint_revealed",
            EventKind::ChallengeCompleted { .. } => "challenge_completed",
            EventKind::ChallengeSkipped { .. } => "challenge_skipped",
            EventKind::ChallengeUnskipped { .. } => "challenge_unskipped",
            EventKind::EarlyUnlockRequested { .. } => "early_unlock_requested",
            EventKind::Paused { .. } => "paused",
            EventKind::Resumed { .. } => "resumed",
            EventKind::QuizGraded { .. } => "quiz_graded",
            EventKind::NotificationSent { .. } => "notification_sent",
            EventKind::IssueOpened { .. } => "issue_opened",
            EventKind::IssueClosed { .. } => "issue_closed",
            EventKind::RepoLinked { .. } => "repo_linked",
            EventKind::EvaluationRecorded { .. } => "evaluation_recorded",
            EventKind::VerificationRecorded { .. } => "verification_recorded",
        }
    }

    /// The challenge this event is about, if any.
    pub fn challenge(&self) -> Option<&str> {
        match self {
            EventKind::ChallengeUnlocked { challenge, .. }
            | EventKind::ChallengeStarted { challenge, .. }
            | EventKind::MilestonePassed { challenge, .. }
            | EventKind::HintRevealed { challenge, .. }
            | EventKind::ChallengeCompleted { challenge, .. }
            | EventKind::ChallengeSkipped { challenge }
            | EventKind::ChallengeUnskipped { challenge }
            | EventKind::EarlyUnlockRequested { challenge }
            | EventKind::QuizGraded { challenge, .. }
            | EventKind::IssueOpened { challenge, .. }
            | EventKind::IssueClosed { challenge, .. }
            | EventKind::RepoLinked { challenge, .. }
            | EventKind::EvaluationRecorded { challenge, .. }
            | EventKind::VerificationRecorded { challenge, .. } => Some(challenge),
            EventKind::ReleaseProcessed { challenge, .. } => challenge.as_deref(),
            EventKind::WorkspaceInitialized { .. }
            | EventKind::Paused { .. }
            | EventKind::Resumed { .. }
            | EventKind::NotificationSent { .. } => None,
        }
    }
}

/// An event line this build does not understand (a newer handforge wrote it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownEvent {
    pub line: usize,
    pub type_name: String,
    pub v: u64,
}

/// The result of decoding a whole log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecodedLog {
    pub events: Vec<Event>,
    /// Lines written by a newer handforge. Read-only commands may continue;
    /// commands that append must refuse.
    pub unknown: Vec<UnknownEvent>,
}

impl DecodedLog {
    pub fn is_read_only(&self) -> bool {
        !self.unknown.is_empty()
    }
}

/// A decoding error with its 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct CodecError {
    pub line: usize,
    pub message: String,
}

/// Encodes one event as a single JSON line (without the trailing newline).
pub fn encode(event: &Event) -> String {
    let payload = serde_json::to_value(&event.kind).expect("event payload serializes");
    let Value::Object(fields) = payload else {
        unreachable!("internally tagged enums serialize to objects")
    };
    let mut obj = Map::new();
    obj.insert("v".into(), Value::from(event.v));
    obj.insert("id".into(), Value::from(event.id.clone()));
    obj.insert("ts".into(), Value::from(event.ts.to_string()));
    obj.insert("learner".into(), Value::from(event.learner.clone()));
    // `type` first, then the payload fields in declaration order.
    if let Some(t) = fields.get("type") {
        obj.insert("type".into(), t.clone());
    }
    for (k, v) in fields {
        if k != "type" {
            obj.insert(k, v);
        }
    }
    serde_json::to_string(&Value::Object(obj)).expect("json")
}

/// Decodes a single line. `Ok(Err(unknown))` means a valid line from a newer version.
pub fn decode_line(line_no: usize, line: &str) -> Result<Result<Event, UnknownEvent>, CodecError> {
    let err = |message: String| CodecError {
        line: line_no,
        message,
    };
    let value: Value =
        serde_json::from_str(line).map_err(|e| err(format!("not valid JSON ({e})")))?;
    let Value::Object(mut obj) = value else {
        return Err(err("expected a JSON object".into()));
    };
    let v = obj
        .remove("v")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| err("missing or invalid `v` (schema version)".into()))?;
    let type_name = obj
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| err("missing `type`".into()))?
        .to_string();
    if v > u64::from(EVENT_SCHEMA) || !KNOWN_TYPES.contains(&type_name.as_str()) {
        return Ok(Err(UnknownEvent {
            line: line_no,
            type_name,
            v,
        }));
    }
    let id = take_string(&mut obj, "id").ok_or_else(|| err("missing `id`".into()))?;
    let ts_raw = take_string(&mut obj, "ts").ok_or_else(|| err("missing `ts`".into()))?;
    let ts: Timestamp = ts_raw
        .parse()
        .map_err(|e| err(format!("invalid `ts` `{ts_raw}` ({e})")))?;
    let learner =
        take_string(&mut obj, "learner").ok_or_else(|| err("missing `learner`".into()))?;
    let kind: EventKind = serde_json::from_value(Value::Object(obj))
        .map_err(|e| err(format!("invalid `{type_name}` event ({e})")))?;
    Ok(Ok(Event {
        v: v as u32,
        id,
        ts,
        learner,
        kind,
    }))
}

fn take_string(obj: &mut Map<String, Value>, key: &str) -> Option<String> {
    match obj.remove(key) {
        Some(Value::String(s)) => Some(s),
        _ => None,
    }
}

/// Decodes a whole JSONL log. Blank lines are ignored. The first corrupt line is an error.
pub fn decode_log(text: &str) -> Result<DecodedLog, CodecError> {
    let mut log = DecodedLog::default();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match decode_line(i + 1, line)? {
            Ok(e) => log.events.push(e),
            Err(u) => log.unknown.push(u),
        }
    }
    Ok(log)
}

/// Sorts events into replay order: by `(ts, id)`, then removes duplicate ids
/// (the same event merged in from two machines).
pub fn replay_order(events: &[Event]) -> Vec<Event> {
    let mut sorted: Vec<Event> = events.to_vec();
    sorted.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.id.cmp(&b.id)));
    sorted.dedup_by(|a, b| a.id == b.id);
    sorted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn ev(id: &str, t: &str, kind: EventKind) -> Event {
        Event {
            v: EVENT_SCHEMA,
            id: id.into(),
            ts: ts(t),
            learner: "lrn_test".into(),
            kind,
        }
    }

    fn samples() -> Vec<EventKind> {
        let t = ts("2027-01-02T10:00:00Z");
        let c = || "jq-lite".to_string();
        vec![
            EventKind::WorkspaceInitialized {
                at: t,
                track: "systems".into(),
            },
            EventKind::ChallengeUnlocked {
                challenge: c(),
                at: t,
                reason: UnlockReason::Init,
            },
            EventKind::ReleaseProcessed {
                slot: t,
                outcome: SlotOutcome::Held,
                challenge: None,
                held: Some(HeldReason::AtLimit),
            },
            EventKind::ChallengeStarted {
                challenge: c(),
                dir: "challenges/01-jq-lite".into(),
                language: "rust".into(),
            },
            EventKind::MilestonePassed {
                challenge: c(),
                milestone: "m1".into(),
                content_version: "0.1.0".into(),
                source: PassSource::Local,
            },
            EventKind::HintRevealed {
                challenge: c(),
                milestone: "m2".into(),
                hint: 1,
            },
            EventKind::ChallengeCompleted {
                challenge: c(),
                ai_use: AiUse::None,
                pledge: true,
                repo_url: Some("https://github.com/me/handforge-jq-lite.git".into()),
                path: None,
                commit: Some("0123456789abcdef0123456789abcdef01234567".into()),
            },
            EventKind::ChallengeSkipped { challenge: c() },
            EventKind::ChallengeUnskipped { challenge: c() },
            EventKind::EarlyUnlockRequested { challenge: c() },
            EventKind::Paused {
                from: t,
                until: Some(t),
            },
            EventKind::Resumed { at: t },
            EventKind::QuizGraded {
                challenge: c(),
                question: 2,
                remembered: true,
            },
            EventKind::NotificationSent {
                channel: "desktop".into(),
                reference: "unlock:jq-lite".into(),
            },
            EventKind::IssueOpened {
                challenge: c(),
                repo: "me/ws".into(),
                number: 3,
                url: "https://x/3".into(),
            },
            EventKind::IssueClosed {
                challenge: c(),
                repo: "me/ws".into(),
                number: 3,
            },
            EventKind::RepoLinked {
                challenge: c(),
                url: "https://github.com/me/x.git".into(),
                path: None,
            },
            EventKind::EvaluationRecorded {
                challenge: c(),
                url: "https://github.com/me/x.git".into(),
                path: None,
                commit: "0123456789abcdef0123456789abcdef01234567".into(),
                content_version: "0.1.0".into(),
                milestones: vec![MilestoneOutcome {
                    milestone: "m1".into(),
                    core: true,
                    passed: true,
                    cases_passed: 4,
                    cases_total: 4,
                }],
                bench: vec![BenchOutcome {
                    workload: "load".into(),
                    passed: true,
                    metrics: BTreeMap::from([("rps".into(), 1000.0)]),
                }],
                verdict: Verdict::Pass,
            },
            EventKind::VerificationRecorded {
                challenge: c(),
                url: "https://github.com/me/x.git".into(),
                commit: "0123456789abcdef0123456789abcdef01234567".into(),
                content_version: "0.2.0".into(),
                outcome: VerificationOutcome::Unreachable,
                milestones: vec![],
            },
        ]
    }

    #[test]
    fn every_kind_roundtrips_and_is_known() {
        let kinds = samples();
        assert_eq!(
            kinds.len(),
            KNOWN_TYPES.len(),
            "add new event kinds to samples()"
        );
        for (i, kind) in kinds.into_iter().enumerate() {
            assert!(KNOWN_TYPES.contains(&kind.type_name()));
            let e = ev(&format!("01JH{i:022}"), "2027-01-02T10:00:00Z", kind);
            let line = encode(&e);
            assert!(line.starts_with("{\"v\":1,\"id\":"), "{line}");
            let back = decode_line(1, &line).unwrap().unwrap();
            assert_eq!(back, e, "{line}");
        }
    }

    #[test]
    fn envelope_field_order() {
        let e = ev(
            "01JH0000000000000000000001",
            "2027-01-02T10:00:00Z",
            EventKind::ChallengeUnlocked {
                challenge: "jq-lite".into(),
                at: ts("2027-01-02T10:00:00Z"),
                reason: UnlockReason::Init,
            },
        );
        assert_eq!(
            encode(&e),
            r#"{"v":1,"id":"01JH0000000000000000000001","ts":"2027-01-02T10:00:00Z","learner":"lrn_test","type":"challenge_unlocked","challenge":"jq-lite","at":"2027-01-02T10:00:00Z","reason":"init"}"#
        );
    }

    #[test]
    fn corrupt_line_reports_line_number() {
        // Scenario: Corrupt line — the error names the line.
        let good = encode(&ev(
            "01JH0000000000000000000001",
            "2027-01-02T10:00:00Z",
            EventKind::Resumed {
                at: ts("2027-01-02T10:00:00Z"),
            },
        ));
        let mut text = String::new();
        for _ in 0..13 {
            text.push_str(&good);
            text.push('\n');
        }
        text.push_str("{not json\n");
        text.push_str(&good);
        let err = decode_log(&text).unwrap_err();
        assert_eq!(err.line, 14);
        assert!(err.to_string().starts_with("line 14:"), "{err}");
    }

    #[test]
    fn invalid_known_event_is_an_error() {
        let line = r#"{"v":1,"id":"x","ts":"2027-01-02T10:00:00Z","learner":"l","type":"hint_revealed","challenge":"a"}"#;
        let err = decode_line(7, line).unwrap_err();
        assert_eq!(err.line, 7);
        assert!(err.message.contains("hint_revealed"));
    }

    #[test]
    fn newer_event_is_tolerated_read_only() {
        // Scenario: Event from a newer version.
        let text = concat!(
            r#"{"v":1,"id":"a","ts":"2027-01-02T10:00:00Z","learner":"l","type":"resumed","at":"2027-01-02T10:00:00Z"}"#,
            "\n",
            r#"{"v":1,"id":"b","ts":"2027-01-02T10:00:01Z","learner":"l","type":"badge_awarded","badge":"x"}"#,
            "\n",
            r#"{"v":2,"id":"c","ts":"2027-01-02T10:00:02Z","learner":"l","type":"resumed","at":"2027-01-02T10:00:00Z"}"#,
            "\n"
        );
        let log = decode_log(text).unwrap();
        assert_eq!(log.events.len(), 1);
        assert_eq!(log.unknown.len(), 2);
        assert_eq!(log.unknown[0].type_name, "badge_awarded");
        assert_eq!(log.unknown[0].line, 2);
        assert!(log.is_read_only());
    }

    #[test]
    fn replay_order_sorts_and_dedups() {
        let k = || EventKind::Resumed {
            at: ts("2027-01-02T10:00:00Z"),
        };
        let events = vec![
            ev("b", "2027-01-02T10:00:01Z", k()),
            ev("a", "2027-01-02T10:00:01Z", k()),
            ev("c", "2027-01-02T10:00:00Z", k()),
            ev("a", "2027-01-02T10:00:01Z", k()),
        ];
        let ids: Vec<_> = replay_order(&events).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["c", "a", "b"]);
    }
}
