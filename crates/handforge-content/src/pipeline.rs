//! The content pipeline's authoring plan (design D20).
//!
//! [`parse_config`] reads `curriculum/pipeline.toml`, and [`plan`] decides,
//! without AI, which `planned` challenges the next run writes. Both are pure:
//! the caller supplies the file text, the catalog, today's date and the
//! harness kinds the CLI supports.

use jiff::civil::Date;
use serde::Serialize;
use thiserror::Error;

use handforge_core::model::Status;

/// The default authoring and review model.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Effort levels the authoring agent accepts.
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// `curriculum/pipeline.toml`, validated.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PipelineConfig {
    /// Scheduled runs do nothing while this is `false`. Manual runs still work.
    pub enabled: bool,
    /// The track the pipeline writes, a directory under `curriculum/`.
    pub track: String,
    /// The learner's first week; the current week is counted from here.
    pub schedule_start: Date,
    /// How many weeks of `ready` content to keep ahead of the current week.
    pub lead_weeks: u32,
    /// At most this many challenges per run.
    pub max_per_run: u32,
    pub model: String,
    pub review_model: String,
    pub effort: String,
    /// Write, gate and review rounds per challenge and run.
    pub max_attempts: u32,
    /// Agent turns per authoring or review invocation.
    pub max_turns: u32,
    /// The spending cap for one run, in US dollars.
    pub max_cost_usd: f64,
}

/// A problem in `pipeline.toml`. Every message names the offending key.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ConfigError {
    #[error("pipeline.toml is not valid TOML: {0}")]
    Syntax(String),
    #[error("`{key}` {problem}")]
    Invalid { key: String, problem: String },
    #[error("`{0}` is required")]
    Missing(&'static str),
    #[error("unknown key `{0}`")]
    Unknown(String),
}

const KEYS: &[&str] = &[
    "schema",
    "enabled",
    "track",
    "schedule_start",
    "lead_weeks",
    "max_per_run",
    "model",
    "review_model",
    "effort",
    "max_attempts",
    "max_turns",
    "max_cost_usd",
];

fn invalid(key: &str, problem: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        key: key.to_string(),
        problem: problem.into(),
    }
}

fn int(t: &toml::Table, key: &str, default: i64, min: i64, what: &str) -> Result<u32, ConfigError> {
    match t.get(key) {
        None => Ok(default as u32),
        Some(toml::Value::Integer(n)) if *n >= min && *n <= u32::MAX as i64 => Ok(*n as u32),
        Some(toml::Value::Integer(n)) => Err(invalid(key, format!("must be {what}, found {n}"))),
        Some(v) => Err(invalid(
            key,
            format!("must be {what}, found {}", v.type_str()),
        )),
    }
}

fn string(t: &toml::Table, key: &str, default: &str) -> Result<String, ConfigError> {
    match t.get(key) {
        None => Ok(default.to_string()),
        Some(toml::Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
        Some(toml::Value::String(_)) => Err(invalid(key, "must not be empty")),
        Some(v) => Err(invalid(
            key,
            format!("must be a string, found {}", v.type_str()),
        )),
    }
}

/// Parses and validates `pipeline.toml`. Invalid values fail here, before any
/// AI is invoked.
pub fn parse_config(text: &str) -> Result<PipelineConfig, ConfigError> {
    let t: toml::Table = toml::from_str(text).map_err(|e| ConfigError::Syntax(e.to_string()))?;
    if let Some(k) = t.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(ConfigError::Unknown(k.clone()));
    }
    if let Some(v) = t.get("schema")
        && v.as_integer() != Some(1)
    {
        return Err(invalid("schema", "must be 1"));
    }
    let enabled = match t.get("enabled") {
        None => true,
        Some(toml::Value::Boolean(b)) => *b,
        Some(v) => {
            return Err(invalid(
                "enabled",
                format!("must be true or false, found {}", v.type_str()),
            ));
        }
    };
    let schedule_start = match t.get("schedule_start") {
        None => return Err(ConfigError::Missing("schedule_start")),
        Some(toml::Value::Datetime(d)) if d.time.is_none() && d.offset.is_none() => {
            let d = d.date.expect("a date without time has a date");
            Date::new(d.year as i16, d.month as i8, d.day as i8)
                .map_err(|e| invalid("schedule_start", e.to_string()))?
        }
        Some(toml::Value::String(s)) => s.parse::<Date>().map_err(|_| {
            invalid(
                "schedule_start",
                format!("must be a date such as 2027-01-04, found \"{s}\""),
            )
        })?,
        Some(_) => {
            return Err(invalid(
                "schedule_start",
                "must be a date such as 2027-01-04",
            ));
        }
    };
    let lead_weeks = int(&t, "lead_weeks", 6, 0, "a whole number of weeks, 0 or more")?;
    let max_per_run = int(&t, "max_per_run", 2, 1, "at least 1")?;
    let max_attempts = int(&t, "max_attempts", 3, 1, "at least 1")?;
    let max_turns = int(&t, "max_turns", 150, 1, "at least 1")?;
    let model = string(&t, "model", DEFAULT_MODEL)?;
    let review_model = string(&t, "review_model", &model)?;
    let effort = string(&t, "effort", "high")?;
    if !EFFORTS.contains(&effort.as_str()) {
        return Err(invalid(
            "effort",
            format!("must be one of {}, found \"{effort}\"", EFFORTS.join(", ")),
        ));
    }
    let track = string(&t, "track", "systems")?;
    if !crate::lint::is_kebab_id(&track) {
        return Err(invalid(
            "track",
            format!("must be a kebab-case track id, found \"{track}\""),
        ));
    }
    let max_cost_usd = match t.get("max_cost_usd") {
        None => 25.0,
        Some(v) => {
            let n = match v {
                toml::Value::Float(f) => *f,
                toml::Value::Integer(i) => *i as f64,
                v => {
                    return Err(invalid(
                        "max_cost_usd",
                        format!("must be a number of US dollars, found {}", v.type_str()),
                    ));
                }
            };
            if !(n.is_finite() && n > 0.0) {
                return Err(invalid(
                    "max_cost_usd",
                    format!("must be more than 0, found {n}"),
                ));
            }
            n
        }
    };
    Ok(PipelineConfig {
        enabled,
        track,
        schedule_start,
        lead_weeks,
        max_per_run,
        model,
        review_model,
        effort,
        max_attempts,
        max_turns,
        max_cost_usd,
    })
}

/// One challenge of the track, in release order.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub harness: Vec<String>,
    /// Prerequisites and earlier parts of its arc: they must be `ready`
    /// before this challenge is written.
    pub requires: Vec<String>,
}

/// What started the run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Trigger {
    /// The weekly schedule.
    #[default]
    Schedule,
    /// A maintainer's manual run, optionally naming the challenge to write
    /// (it must be the next `planned` one) and how many to write. Without a
    /// count, a manual run aims for the same target as a scheduled run.
    Manual {
        id: Option<String>,
        count: Option<u32>,
    },
    /// A revision of a `ready` challenge for a `content-issue` issue.
    Revision { id: String, issue: u64 },
}

/// A challenge the run should write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedChallenge {
    pub id: String,
    pub week: usize,
    pub title: String,
    /// The content branch, also used in the private reference repository.
    pub branch: String,
    /// The `content-issue` issue a revision run addresses.
    pub issue: Option<u64>,
}

/// Why the plan ends before reaching its count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Stop {
    /// The next challenge needs harness kinds this CLI doesn't support.
    /// Nothing at or after it is written.
    Harness {
        id: String,
        week: usize,
        missing: Vec<String>,
        /// The title of the issue the workflow opens or updates.
        issue_title: String,
    },
    /// The next challenge is a `draft` a maintainer is writing by hand.
    Draft { id: String, week: usize },
    /// The next challenge builds on challenges that aren't `ready` yet
    /// (usually written earlier in this run). A later run writes it, once
    /// they are merged.
    Waiting {
        id: String,
        week: usize,
        on: Vec<String>,
    },
}

/// The result of [`plan`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// `schedule`, `manual` or `revision`.
    pub trigger: &'static str,
    /// Set when the run does nothing without planning (`disabled`).
    pub skipped: Option<&'static str>,
    /// The learner's current week (0 before `schedule_start`).
    pub week: u32,
    /// How many challenges should be `ready` now.
    pub target: usize,
    /// How many are.
    pub ready: usize,
    pub challenges: Vec<PlannedChallenge>,
    pub stop: Option<Stop>,
}

/// A manual run that can't be planned.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlanError {
    #[error("`{0}` is not in the track")]
    UnknownChallenge(String),
    #[error(
        "`{id}` is {status}, not planned; revise a ready challenge with a revision run instead"
    )]
    NotPlanned { id: String, status: &'static str },
    #[error(
        "`{id}` can't be written yet: `{next}` comes first in the track, and challenges are written in track order"
    )]
    NotNext { id: String, next: String },
    #[error("the count must be at least 1")]
    ZeroCount,
    #[error("`{id}` is {status}; revision runs revise ready challenges")]
    NotReady { id: String, status: &'static str },
}

/// `floor(days since schedule_start / 7) + 1`, or 0 before the start.
pub fn current_week(schedule_start: Date, today: Date) -> u32 {
    if today < schedule_start {
        return 0;
    }
    let days = today.duration_since(schedule_start).as_secs() / 86_400;
    (days / 7) as u32 + 1
}

/// The issue title for a missing harness kind.
pub fn harness_issue_title(missing: &[String], week: usize) -> String {
    let kinds: Vec<String> = missing.iter().map(|k| format!("`{k}`")).collect();
    format!(
        "Content pipeline blocked: harness kind{} {} needed for week {week}",
        if missing.len() == 1 { "" } else { "s" },
        kinds.join(", ")
    )
}

/// Decides which challenges this run writes: the earliest `planned`
/// challenges in track order, enough to reach `min(len, week + lead_weeks)`
/// ready challenges, at most `max_per_run`. It stops at the first challenge
/// that needs a harness kind outside `capabilities`, that is a draft, or
/// whose prerequisites aren't ready yet. A revision run plans exactly the
/// named `ready` challenge.
pub fn plan(
    config: &PipelineConfig,
    catalog: &[CatalogEntry],
    today: Date,
    capabilities: &[&str],
    trigger: &Trigger,
) -> Result<Plan, PlanError> {
    let trigger_name = match trigger {
        Trigger::Schedule => "schedule",
        Trigger::Manual { .. } => "manual",
        Trigger::Revision { .. } => "revision",
    };
    let week = current_week(config.schedule_start, today);
    let target = catalog
        .len()
        .min(week as usize + config.lead_weeks as usize);
    let ready = catalog.iter().filter(|e| e.status == Status::Ready).count();
    let mut out = Plan {
        trigger: trigger_name,
        skipped: None,
        week,
        target,
        ready,
        challenges: Vec::new(),
        stop: None,
    };
    if *trigger == Trigger::Schedule && !config.enabled {
        out.skipped = Some("disabled");
        return Ok(out);
    }
    if let Trigger::Revision { id, issue } = trigger {
        let Some((i, e)) = catalog.iter().enumerate().find(|(_, e)| &e.id == id) else {
            return Err(PlanError::UnknownChallenge(id.clone()));
        };
        if e.status != Status::Ready {
            return Err(PlanError::NotReady {
                id: id.clone(),
                status: e.status.as_str(),
            });
        }
        out.challenges.push(PlannedChallenge {
            id: e.id.clone(),
            week: i + 1,
            title: e.title.clone(),
            branch: format!("content/{}-fix-{issue}", e.id),
            issue: Some(*issue),
        });
        return Ok(out);
    }
    let by_target = target
        .saturating_sub(ready)
        .min(config.max_per_run as usize);
    let next = catalog.iter().position(|e| e.status != Status::Ready);
    let want = match trigger {
        Trigger::Schedule
        | Trigger::Manual {
            id: None,
            count: None,
        } => by_target,
        Trigger::Revision { .. } => unreachable!("planned above"),
        Trigger::Manual { count: Some(0), .. } => return Err(PlanError::ZeroCount),
        Trigger::Manual {
            id: None,
            count: Some(n),
        } => *n as usize,
        Trigger::Manual {
            id: Some(id),
            count,
        } => {
            let Some(e) = catalog.iter().find(|e| &e.id == id) else {
                return Err(PlanError::UnknownChallenge(id.clone()));
            };
            if e.status != Status::Planned {
                return Err(PlanError::NotPlanned {
                    id: id.clone(),
                    status: e.status.as_str(),
                });
            }
            let next = &catalog[next.expect("a planned challenge exists")];
            if &next.id != id {
                return Err(PlanError::NotNext {
                    id: id.clone(),
                    next: next.id.clone(),
                });
            }
            count.unwrap_or(1) as usize
        }
    };
    let Some(start) = next else {
        return Ok(out);
    };
    for (i, e) in catalog.iter().enumerate().skip(start) {
        if out.challenges.len() >= want {
            break;
        }
        let week = i + 1;
        match e.status {
            Status::Ready => continue,
            Status::Draft => {
                out.stop = Some(Stop::Draft {
                    id: e.id.clone(),
                    week,
                });
                break;
            }
            Status::Planned => {}
        }
        let missing: Vec<String> = e
            .harness
            .iter()
            .filter(|k| !capabilities.contains(&k.as_str()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            out.stop = Some(Stop::Harness {
                id: e.id.clone(),
                week,
                issue_title: harness_issue_title(&missing, week),
                missing,
            });
            break;
        }
        let waiting: Vec<String> = e
            .requires
            .iter()
            .filter(|r| {
                catalog
                    .iter()
                    .find(|c| &c.id == *r)
                    .is_none_or(|c| c.status != Status::Ready)
            })
            .cloned()
            .collect();
        if !waiting.is_empty() {
            out.stop = Some(Stop::Waiting {
                id: e.id.clone(),
                week,
                on: waiting,
            });
            break;
        }
        out.challenges.push(PlannedChallenge {
            id: e.id.clone(),
            week,
            title: e.title.clone(),
            branch: format!("content/{}", e.id),
            issue: None,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS: &[&str] = &["cli", "tcp", "http"];

    fn date(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn config(extra: &str) -> PipelineConfig {
        parse_config(&format!("schedule_start = 2027-01-04\n{extra}")).unwrap()
    }

    /// 20 challenges: the first `ready` are ready; week 12 needs `udp`.
    fn catalog(ready: usize) -> Vec<CatalogEntry> {
        (1..=20)
            .map(|w| CatalogEntry {
                id: format!("c{w:02}"),
                title: format!("Challenge {w}"),
                status: if w <= ready {
                    Status::Ready
                } else {
                    Status::Planned
                },
                harness: vec![if w == 12 { "udp" } else { "cli" }.to_string()],
                requires: Vec::new(),
            })
            .collect()
    }

    fn ids(p: &Plan) -> Vec<&str> {
        p.challenges.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn defaults() {
        let c = config("");
        assert!(c.enabled);
        assert_eq!(c.track, "systems");
        assert_eq!((c.lead_weeks, c.max_per_run, c.max_attempts), (6, 2, 3));
        assert_eq!(c.model, DEFAULT_MODEL);
        assert_eq!(c.review_model, DEFAULT_MODEL);
        assert_eq!(c.effort, "high");
        assert!(c.max_cost_usd > 0.0);
        let c = config("model = \"claude-sonnet-5-5\"");
        assert_eq!(
            c.review_model, "claude-sonnet-5-5",
            "review defaults to the author model"
        );
        let c = parse_config("schedule_start = \"2027-01-04\"\n").unwrap();
        assert_eq!(
            c.schedule_start,
            date("2027-01-04"),
            "a quoted date works too"
        );
    }

    #[test]
    fn current_week_counts_from_the_start() {
        let s = date("2027-01-04");
        assert_eq!(current_week(s, date("2027-01-03")), 0);
        assert_eq!(current_week(s, date("2027-01-04")), 1);
        assert_eq!(current_week(s, date("2027-01-10")), 1);
        assert_eq!(current_week(s, date("2027-01-11")), 2);
        assert_eq!(current_week(s, date("2027-02-14")), 6);
    }

    #[test]
    fn on_target() {
        // Scenario: On target.
        let p = plan(
            &config(""),
            &catalog(12),
            date("2027-02-14"),
            CAPS,
            &Trigger::Schedule,
        )
        .unwrap();
        assert_eq!((p.week, p.target, p.ready), (6, 12, 12));
        assert!(p.challenges.is_empty());
        assert_eq!(p.stop, None);
    }

    #[test]
    fn behind_target_on_schedule() {
        // Scenarios: Behind target; Weekly run on schedule.
        let p = plan(
            &config("max_per_run = 2"),
            &catalog(9),
            date("2027-02-14"),
            CAPS,
            &Trigger::Schedule,
        )
        .unwrap();
        assert_eq!(p.trigger, "schedule");
        assert_eq!(ids(&p), ["c10", "c11"]);
        assert_eq!(p.challenges[0].week, 10);
        assert_eq!(p.challenges[0].branch, "content/c10");
        // The next run continues toward the target.
        let mut cat = catalog(9);
        cat[9].status = Status::Ready;
        cat[10].status = Status::Ready;
        let p = plan(
            &config("max_per_run = 2"),
            &cat,
            date("2027-02-14"),
            CAPS,
            &Trigger::Schedule,
        )
        .unwrap();
        assert!(p.challenges.is_empty(), "week 12 needs udp");
        assert!(matches!(p.stop, Some(Stop::Harness { week: 12, .. })));
    }

    #[test]
    fn target_is_capped_at_the_track_length() {
        let p = plan(
            &config("lead_weeks = 50"),
            &catalog(19),
            date("2027-02-14"),
            CAPS,
            &Trigger::Schedule,
        )
        .unwrap();
        assert_eq!(p.target, 20);
        assert_eq!(ids(&p), ["c20"]);
    }

    #[test]
    fn manual_run_for_one_challenge() {
        // Scenario: Manual run for one challenge.
        let t = Trigger::Manual {
            id: Some("c07".into()),
            count: None,
        };
        let p = plan(&config(""), &catalog(6), date("2027-01-04"), CAPS, &t).unwrap();
        assert_eq!(p.trigger, "manual");
        assert_eq!(ids(&p), ["c07"]);
        // Only the earliest planned challenge can be named.
        let t = Trigger::Manual {
            id: Some("c08".into()),
            count: None,
        };
        let e = plan(&config(""), &catalog(6), date("2027-01-04"), CAPS, &t).unwrap_err();
        assert_eq!(
            e,
            PlanError::NotNext {
                id: "c08".into(),
                next: "c07".into()
            }
        );
        let t = Trigger::Manual {
            id: Some("c01".into()),
            count: None,
        };
        assert!(matches!(
            plan(&config(""), &catalog(6), date("2027-01-04"), CAPS, &t),
            Err(PlanError::NotPlanned { .. })
        ));
        let t = Trigger::Manual {
            id: Some("nope".into()),
            count: None,
        };
        assert!(matches!(
            plan(&config(""), &catalog(6), date("2027-01-04"), CAPS, &t),
            Err(PlanError::UnknownChallenge(_))
        ));
    }

    #[test]
    fn manual_count_writes_ahead_of_the_target() {
        let t = Trigger::Manual {
            id: None,
            count: Some(3),
        };
        let p = plan(&config(""), &catalog(12), date("2027-02-14"), CAPS, &t).unwrap();
        assert_eq!(p.target, 12, "on target, yet a manual count writes ahead");
        assert_eq!(ids(&p), ["c13", "c14", "c15"]);
    }

    #[test]
    fn pipeline_disabled() {
        // Scenario: Pipeline disabled.
        let c = config("enabled = false");
        let p = plan(
            &c,
            &catalog(0),
            date("2027-02-14"),
            CAPS,
            &Trigger::Schedule,
        )
        .unwrap();
        assert_eq!(p.skipped, Some("disabled"));
        assert!(p.challenges.is_empty());
        // A maintainer's manual run still plans.
        let t = Trigger::Manual {
            id: None,
            count: None,
        };
        let p = plan(&c, &catalog(0), date("2027-02-14"), CAPS, &t).unwrap();
        assert_eq!(p.skipped, None);
        assert_eq!(p.challenges.len(), 2);
    }

    #[test]
    fn invalid_configuration() {
        // Scenario: Invalid configuration.
        let e = parse_config("schedule_start = 2027-01-04\nlead_weeks = -1\n").unwrap_err();
        assert!(e.to_string().contains("`lead_weeks`"), "{e}");
        for (text, key) in [
            ("max_per_run = 0", "max_per_run"),
            ("max_attempts = 0", "max_attempts"),
            ("effort = \"extreme\"", "effort"),
            ("max_cost_usd = 0", "max_cost_usd"),
            ("model = \"\"", "model"),
            ("enabled = \"yes\"", "enabled"),
            ("lead_weeks = \"six\"", "lead_weeks"),
            ("track = \"Systems\"", "track"),
            ("max_turns = 0", "max_turns"),
        ] {
            let e = parse_config(&format!("schedule_start = 2027-01-04\n{text}\n")).unwrap_err();
            assert!(e.to_string().contains(&format!("`{key}`")), "{text}: {e}");
        }
        assert_eq!(
            parse_config("").unwrap_err(),
            ConfigError::Missing("schedule_start")
        );
        assert!(matches!(
            parse_config("schedule_start = 2027-01-04\nlead_weekz = 3\n"),
            Err(ConfigError::Unknown(k)) if k == "lead_weekz"
        ));
        assert!(matches!(
            parse_config("schedule_start = \"next monday\"\n"),
            Err(ConfigError::Invalid { key, .. }) if key == "schedule_start"
        ));
        assert!(matches!(
            parse_config("schedule_start = "),
            Err(ConfigError::Syntax(_))
        ));
    }

    #[test]
    fn udp_harness_missing() {
        // Scenario: UDP harness missing. Weeks 1–10 ready; the plan reaches week 12.
        let t = Trigger::Manual {
            id: None,
            count: Some(5),
        };
        let p = plan(&config(""), &catalog(10), date("2027-02-14"), CAPS, &t).unwrap();
        assert_eq!(ids(&p), ["c11"], "nothing at or after week 12 is written");
        assert_eq!(
            p.stop,
            Some(Stop::Harness {
                id: "c12".into(),
                week: 12,
                missing: vec!["udp".into()],
                issue_title: "Content pipeline blocked: harness kind `udp` needed for week 12"
                    .into(),
            })
        );
        // Once the CLI supports it, the plan continues.
        let p = plan(
            &config(""),
            &catalog(10),
            date("2027-02-14"),
            &["cli", "udp"],
            &t,
        )
        .unwrap();
        assert_eq!(ids(&p), ["c11", "c12", "c13", "c14", "c15"]);
    }

    #[test]
    fn a_draft_stops_the_plan() {
        let mut cat = catalog(6);
        cat[7].status = Status::Draft;
        let t = Trigger::Manual {
            id: None,
            count: Some(3),
        };
        let p = plan(&config(""), &cat, date("2027-01-04"), CAPS, &t).unwrap();
        assert_eq!(ids(&p), ["c07"]);
        assert_eq!(
            p.stop,
            Some(Stop::Draft {
                id: "c08".into(),
                week: 8
            })
        );
    }

    #[test]
    fn an_arc_part_waits_for_the_earlier_part_to_merge() {
        // c08 builds on c07; both are planned, so this run writes only c07.
        let mut cat = catalog(6);
        cat[7].requires = vec!["c07".into()];
        let t = Trigger::Manual {
            id: None,
            count: Some(3),
        };
        let p = plan(&config(""), &cat, date("2027-01-04"), CAPS, &t).unwrap();
        assert_eq!(ids(&p), ["c07"]);
        assert_eq!(
            p.stop,
            Some(Stop::Waiting {
                id: "c08".into(),
                week: 8,
                on: vec!["c07".into()],
            })
        );
        // Once c07 is merged (ready), the next run writes c08.
        cat[6].status = Status::Ready;
        let p = plan(&config(""), &cat, date("2027-01-04"), CAPS, &t).unwrap();
        assert_eq!(ids(&p), ["c08", "c09", "c10"]);
        assert_eq!(p.stop, None);
    }

    #[test]
    fn revision_plans_one_ready_challenge() {
        let t = Trigger::Revision {
            id: "c03".into(),
            issue: 42,
        };
        // Revisions run even when the schedule is disabled and on target.
        let p = plan(
            &config("enabled = false"),
            &catalog(12),
            date("2027-01-04"),
            CAPS,
            &t,
        )
        .unwrap();
        assert_eq!(p.trigger, "revision");
        assert_eq!(p.skipped, None);
        assert_eq!(
            p.challenges,
            [PlannedChallenge {
                id: "c03".into(),
                week: 3,
                title: "Challenge 3".into(),
                branch: "content/c03-fix-42".into(),
                issue: Some(42),
            }]
        );
        let t = Trigger::Revision {
            id: "c13".into(),
            issue: 1,
        };
        let err = plan(&config(""), &catalog(12), date("2027-01-04"), CAPS, &t).unwrap_err();
        assert_eq!(
            err.to_string(),
            "`c13` is planned; revision runs revise ready challenges"
        );
        let t = Trigger::Revision {
            id: "nope".into(),
            issue: 1,
        };
        assert!(matches!(
            plan(&config(""), &catalog(12), date("2027-01-04"), CAPS, &t),
            Err(PlanError::UnknownChallenge(_))
        ));
    }
}
