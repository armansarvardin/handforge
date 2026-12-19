//! Serde models for `track.toml`, `topics.toml` and `challenge.toml`.
//!
//! The models are deliberately permissive where the linter needs to report a
//! readable error (for example `difficulty` parses any small integer so the
//! linter can say "must be between 1 and 5"), and strict where a typo would
//! otherwise be silently ignored (`deny_unknown_fields`).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// The content schema version this build of handforge understands.
pub const CONTENT_SCHEMA: u32 = 1;

// ---------------------------------------------------------------------------
// track.toml
// ---------------------------------------------------------------------------

/// `track.toml`: a track and its ordered tiers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackManifest {
    pub schema: u32,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "tier", default)]
    pub tiers: Vec<Tier>,
}

/// One tier of a track. The order of challenges across tiers is the release order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub challenges: Vec<String>,
}

impl TrackManifest {
    /// Challenge ids in release order, with the tier each belongs to.
    pub fn ordered_ids(&self) -> Vec<(&str, &Tier)> {
        self.tiers
            .iter()
            .flat_map(|t| t.challenges.iter().map(move |c| (c.as_str(), t)))
            .collect()
    }

    /// The 0-based position of a challenge in release order.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.ordered_ids().iter().position(|(c, _)| *c == id)
    }
}

// ---------------------------------------------------------------------------
// topics.toml
// ---------------------------------------------------------------------------

/// `topics.toml`: the topic taxonomy of a track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopicsManifest {
    pub schema: u32,
    #[serde(rename = "topic", default)]
    pub topics: Vec<Topic>,
}

/// One topic, such as `storage/lsm-tree`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub id: String,
    pub name: String,
    pub skill_area: SkillArea,
}

impl TopicsManifest {
    pub fn get(&self, id: &str) -> Option<&Topic> {
        self.topics.iter().find(|t| t.id == id)
    }
}

/// The core skill areas every challenge and topic belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkillArea {
    AlgorithmsAndDataStructures,
    SystemDesign,
    Performance,
}

impl SkillArea {
    pub const ALL: [SkillArea; 3] = [
        SkillArea::AlgorithmsAndDataStructures,
        SkillArea::SystemDesign,
        SkillArea::Performance,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SkillArea::AlgorithmsAndDataStructures => "algorithms-and-data-structures",
            SkillArea::SystemDesign => "system-design",
            SkillArea::Performance => "performance",
        }
    }
}

impl fmt::Display for SkillArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// challenge.toml
// ---------------------------------------------------------------------------

/// `challenge.toml`: one challenge package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChallengeManifest {
    pub schema: u32,
    pub id: String,
    pub title: String,
    pub status: Status,
    /// 1–5. Parsed as a plain integer so the linter can explain bad values.
    pub difficulty: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_world_system: Option<String>,
    #[serde(default)]
    pub skill_areas: Vec<SkillArea>,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc: Option<ArcRef>,
    /// Check-harness kinds the challenge needs (`cli`, `tcp`, `http`, `udp`, `browser`, `sim`).
    #[serde(default)]
    pub harness: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oracle: Option<Oracle>,
    /// A one-paragraph summary. Used for planned entries and the roadmap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub languages: BTreeMap<String, LanguageSpec>,
    #[serde(default)]
    pub milestones: Vec<Milestone>,
    /// Optional benchmark file, relative to the challenge directory (e.g. `bench.toml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bench: Option<String>,
}

impl ChallengeManifest {
    pub fn milestone(&self, id: &str) -> Option<&Milestone> {
        self.milestones.iter().find(|m| m.id == id)
    }

    pub fn core_milestones(&self) -> impl Iterator<Item = &Milestone> {
        self.milestones.iter().filter(|m| m.core)
    }

    /// The 1-based number of a milestone (`m3` → 3 when it is the third milestone).
    pub fn milestone_number(&self, id: &str) -> Option<usize> {
        self.milestones
            .iter()
            .position(|m| m.id == id)
            .map(|i| i + 1)
    }

    pub fn is_frontend(&self) -> bool {
        matches!(self.kind, Kind::Frontend | Kind::Fullstack)
    }
}

/// Publication status of a challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Planned,
    Draft,
    Ready,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Planned => "planned",
            Status::Draft => "draft",
            Status::Ready => "ready",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the learner builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Systems,
    Frontend,
    Fullstack,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Systems => "systems",
            Kind::Frontend => "frontend",
            Kind::Fullstack => "fullstack",
        }
    }
}

/// Estimated hours for the core milestones and for the stretch goals.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    pub core: f64,
    #[serde(default)]
    pub stretch: f64,
}

/// Membership of a multi-week arc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcRef {
    pub id: String,
    pub part: u32,
}

/// How a challenge's checks are proven passable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Oracle {
    /// A reference solution in the private `handforge-reference` repository.
    Reference,
    /// A widely available implementation of the same format or protocol.
    External {
        /// Adapter command; `{port}` and `{fixtures}` are substituted like in checks.
        command: String,
        /// Executables that must be on `PATH` (for example `jq`).
        #[serde(default)]
        requires: Vec<String>,
        /// Milestone or case ids that the reference solution proves instead.
        #[serde(default)]
        reference_for: Vec<String>,
        /// Optional command for server challenges that need a separate server process.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
    },
}

/// Build and run commands for one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageSpec {
    pub build: String,
    pub run: String,
    /// The binary name substituted for `{bin}`; defaults to the challenge id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deps: Option<DependencyPolicy>,
}

/// Which third-party packages a solution may depend on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyPolicy {
    pub policy: PolicyKind,
    #[serde(default)]
    pub allow: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyKind {
    StdOnly,
    Allowlist,
}

/// One milestone of a challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    pub core: bool,
    pub checks: String,
    /// A performance milestone is gated by `handforge bench` as well as its checks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub performance: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: &str = r#"
schema = 1
id = "systems"
title = "Build Your Own Systems"

[[tier]]
id = "foundations"
title = "Foundations"
challenges = ["jq-lite", "grep-regex"]

[[tier]]
id = "networked"
title = "Networked systems"
challenges = ["redis-protocol"]
"#;

    const TOPICS: &str = r#"
schema = 1

[[topic]]
id = "parsing/recursive-descent"
name = "Recursive descent parsing"
skill_area = "algorithms-and-data-structures"

[[topic]]
id = "networking/tcp"
name = "TCP sockets"
skill_area = "system-design"
"#;

    const READY: &str = r#"
schema = 1
id = "http-server"
title = "Build your own HTTP/1.1 server"
status = "ready"
difficulty = 2
hours = { core = 6, stretch = 4 }
kind = "systems"
real_world_system = "nginx / hyper"
skill_areas = ["system-design", "performance"]
topics = ["networking/tcp"]
prerequisites = []
harness = ["tcp", "http"]
oracle = { kind = "reference" }

[languages.rust]
build = "cargo build --release --quiet"
run = "target/release/{bin}"
deps = { policy = "allowlist", allow = ["anyhow", "clap"], reason = "Parse HTTP yourself." }

[[milestones]]
id = "m1"
title = "Accept connections and answer one request"
core = true
checks = "checks/m1.toml"

[[milestones]]
id = "m4"
title = "Throughput"
core = false
checks = "checks/m4.toml"
performance = true
"#;

    const PLANNED: &str = r#"
schema = 1
id = "redis-protocol"
title = "Redis 1: RESP, event loop and core commands"
status = "planned"
difficulty = 3
kind = "systems"
real_world_system = "Redis / Valkey"
skill_areas = ["system-design"]
topics = ["networking/tcp"]
arc = { id = "redis", part = 1 }
harness = ["tcp"]
summary = "Speak RESP over TCP."
"#;

    const EXTERNAL: &str = r#"
schema = 1
id = "jq-lite"
title = "Build your own jq"
status = "draft"
difficulty = 1
kind = "systems"
skill_areas = ["algorithms-and-data-structures"]
oracle = { kind = "external", command = "jq", requires = ["jq"], reference_for = ["m4"] }
"#;

    fn roundtrip<T>(text: &str) -> T
    where
        T: serde::de::DeserializeOwned + Serialize + PartialEq + std::fmt::Debug,
    {
        let parsed: T = toml::from_str(text).expect("parse");
        let again: T =
            toml::from_str(&toml::to_string(&parsed).expect("serialize")).expect("reparse");
        assert_eq!(parsed, again);
        parsed
    }

    #[test]
    fn track_roundtrip_and_order() {
        let t: TrackManifest = roundtrip(TRACK);
        let ids: Vec<_> = t.ordered_ids().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["jq-lite", "grep-regex", "redis-protocol"]);
        assert_eq!(t.position("redis-protocol"), Some(2));
        assert_eq!(t.ordered_ids()[2].1.id, "networked");
    }

    #[test]
    fn topics_roundtrip() {
        let t: TopicsManifest = roundtrip(TOPICS);
        assert_eq!(t.topics.len(), 2);
        assert_eq!(
            t.get("networking/tcp").unwrap().skill_area,
            SkillArea::SystemDesign
        );
    }

    #[test]
    fn ready_manifest_roundtrip() {
        let m: ChallengeManifest = roundtrip(READY);
        assert_eq!(m.status, Status::Ready);
        assert_eq!(m.oracle, Some(Oracle::Reference));
        assert_eq!(
            m.languages["rust"].deps.as_ref().unwrap().policy,
            PolicyKind::Allowlist
        );
        assert_eq!(m.core_milestones().count(), 1);
        assert!(m.milestone("m4").unwrap().performance);
        assert_eq!(m.milestone_number("m4"), Some(2));
    }

    #[test]
    fn planned_manifest_roundtrip() {
        let m: ChallengeManifest = roundtrip(PLANNED);
        assert_eq!(
            m.arc,
            Some(ArcRef {
                id: "redis".into(),
                part: 1
            })
        );
        assert!(m.milestones.is_empty());
        assert_eq!(m.harness, ["tcp"]);
    }

    #[test]
    fn external_oracle_roundtrip() {
        let m: ChallengeManifest = roundtrip(EXTERNAL);
        match m.oracle {
            Some(Oracle::External {
                command,
                requires,
                reference_for,
                server,
            }) => {
                assert_eq!(command, "jq");
                assert_eq!(requires, ["jq"]);
                assert_eq!(reference_for, ["m4"]);
                assert!(server.is_none());
            }
            other => panic!("unexpected oracle {other:?}"),
        }
    }

    #[test]
    fn unknown_field_rejected() {
        let bad = READY.replace("kind = \"systems\"", "kind = \"systems\"\ncolour = \"red\"");
        let err = toml::from_str::<ChallengeManifest>(&bad).unwrap_err();
        assert!(err.to_string().contains("colour"), "{err}");
    }

    #[test]
    fn difficulty_out_of_range_still_parses_for_lint() {
        let bad = READY.replace("difficulty = 2", "difficulty = 7");
        let m: ChallengeManifest = toml::from_str(&bad).unwrap();
        assert_eq!(m.difficulty, 7);
    }
}
