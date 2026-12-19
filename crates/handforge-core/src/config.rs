//! The workspace configuration file, `handforge.toml`.
//!
//! Parsing is done by hand on top of a [`toml::Table`] so that every invalid
//! value is reported with the key, the bad value and the allowed values.

use std::fmt;

use jiff::civil::Time;
use serde::{Deserialize, Serialize};

use crate::time::Weekday;

/// Default content repository on GitHub.
pub const DEFAULT_CONTENT_REPO: &str = "armansarvardin/handforge";

/// The validated configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub learner: Learner,
    pub track: String,
    /// IANA time zone name, for example `Asia/Almaty`.
    pub timezone: String,
    pub release_day: Weekday,
    pub release_time: Time,
    pub max_active: u32,
    pub viewer: Viewer,
    pub language: String,
    pub guard: GuardLevel,
    pub content: ContentConfig,
    pub notify: NotifyConfig,
    pub git: GitConfig,
    pub submission: SubmissionConfig,
    pub bench: BenchConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learner {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Viewer {
    Terminal,
    Html,
    Pdf,
}

impl Viewer {
    pub const ALLOWED: &'static [&'static str] = &["terminal", "html", "pdf"];

    pub fn parse(s: &str) -> Option<Viewer> {
        match s {
            "terminal" => Some(Viewer::Terminal),
            "html" => Some(Viewer::Html),
            "pdf" => Some(Viewer::Pdf),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Viewer::Terminal => "terminal",
            Viewer::Html => "html",
            Viewer::Pdf => "pdf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuardLevel {
    Tutor,
    Strict,
    Off,
}

impl GuardLevel {
    pub const ALLOWED: &'static [&'static str] = &["tutor", "strict", "off"];

    pub fn parse(s: &str) -> Option<GuardLevel> {
        match s {
            "tutor" => Some(GuardLevel::Tutor),
            "strict" => Some(GuardLevel::Strict),
            "off" => Some(GuardLevel::Off),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GuardLevel::Tutor => "tutor",
            GuardLevel::Strict => "strict",
            GuardLevel::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContentSourceKind {
    /// GitHub Releases of `content.repo`.
    Release,
    /// A local directory (a git checkout or an unpacked bundle).
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentConfig {
    pub source: ContentSourceKind,
    pub repo: String,
    pub path: Option<String>,
    pub auto_update: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyConfig {
    pub desktop: bool,
    pub github_issues: bool,
    /// `owner/name` of the repository that receives release issues.
    pub issues_repo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitConfig {
    pub auto_commit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionConfig {
    pub owner: Option<String>,
    pub prefix: String,
    /// Build time limit during evaluation, in seconds.
    pub build_timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchConfig {
    pub scale: f64,
}

/// A configuration problem, always naming the key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("handforge.toml is not valid TOML: {0}")]
    Syntax(String),
    #[error("invalid value `{value}` for `{key}` in handforge.toml; allowed values: {allowed}")]
    Invalid {
        key: String,
        value: String,
        allowed: String,
    },
    #[error("unknown key `{key}` in handforge.toml")]
    UnknownKey { key: String },
    #[error("missing required key `{key}` in handforge.toml")]
    Missing { key: String },
}

/// Values used when a key is absent.
#[derive(Debug, Clone)]
pub struct Defaults {
    /// The system time zone (IANA name), supplied by the caller.
    pub timezone: String,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            timezone: "UTC".to_string(),
        }
    }
}

impl Config {
    /// A configuration with every default, for `init --yes`.
    pub fn defaults(learner: Learner, defaults: &Defaults) -> Config {
        Config {
            learner,
            track: "systems".into(),
            timezone: defaults.timezone.clone(),
            release_day: Weekday::Mon,
            release_time: Time::constant(9, 0, 0, 0),
            max_active: 2,
            viewer: Viewer::Terminal,
            language: "rust".into(),
            guard: GuardLevel::Tutor,
            content: ContentConfig {
                source: ContentSourceKind::Release,
                repo: DEFAULT_CONTENT_REPO.into(),
                path: None,
                auto_update: true,
            },
            notify: NotifyConfig {
                desktop: true,
                github_issues: false,
                issues_repo: None,
            },
            git: GitConfig { auto_commit: false },
            submission: SubmissionConfig {
                owner: None,
                prefix: "handforge-".into(),
                build_timeout_secs: 600,
            },
            bench: BenchConfig { scale: 1.0 },
        }
    }

    /// Parses and validates `handforge.toml`.
    pub fn parse(text: &str, defaults: &Defaults) -> Result<Config, ConfigError> {
        let table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| ConfigError::Syntax(e.to_string()))?;
        let mut r = Reader {
            table: &table,
            prefix: "",
        };
        r.check_keys(&[
            "track",
            "timezone",
            "release_day",
            "release_time",
            "max_active",
            "viewer",
            "language",
            "guard",
            "learner",
            "content",
            "notify",
            "git",
            "submission",
            "bench",
        ])?;

        let learner_t = r.table("learner")?;
        let mut lr = Reader {
            table: &learner_t,
            prefix: "learner.",
        };
        lr.check_keys(&["id", "name"])?;
        let learner = Learner {
            id: lr.string("id")?.ok_or(ConfigError::Missing {
                key: "learner.id".into(),
            })?,
            name: lr.string("name")?.unwrap_or_default(),
        };
        let mut cfg = Config::defaults(learner, defaults);

        if let Some(v) = r.string("track")? {
            cfg.track = v;
        }
        if let Some(v) = r.string("timezone")? {
            if jiff::tz::TimeZone::get(&v).is_err() {
                return Err(ConfigError::Invalid {
                    key: "timezone".into(),
                    value: v,
                    allowed: "an IANA time zone name such as `Europe/Berlin` or `Asia/Almaty`"
                        .into(),
                });
            }
            cfg.timezone = v;
        }
        if let Some(v) = r.string("release_day")? {
            cfg.release_day = Weekday::parse(&v).ok_or_else(|| ConfigError::Invalid {
                key: "release_day".into(),
                value: v.clone(),
                allowed: Weekday::ALLOWED.join(", "),
            })?;
        }
        if let Some(v) = r.string("release_time")? {
            cfg.release_time = parse_hhmm(&v).ok_or_else(|| ConfigError::Invalid {
                key: "release_time".into(),
                value: v.clone(),
                allowed: "a 24-hour time HH:MM, 00:00 to 23:59".into(),
            })?;
        }
        if let Some(v) = r.integer("max_active")? {
            if !(1..=10).contains(&v) {
                return Err(ConfigError::Invalid {
                    key: "max_active".into(),
                    value: v.to_string(),
                    allowed: "an integer from 1 to 10".into(),
                });
            }
            cfg.max_active = v as u32;
        }
        if let Some(v) = r.string("viewer")? {
            cfg.viewer = Viewer::parse(&v).ok_or_else(|| ConfigError::Invalid {
                key: "viewer".into(),
                value: v.clone(),
                allowed: Viewer::ALLOWED.join(", "),
            })?;
        }
        if let Some(v) = r.string("language")? {
            if !LANGUAGES.contains(&v.as_str()) {
                return Err(ConfigError::Invalid {
                    key: "language".into(),
                    value: v,
                    allowed: LANGUAGES.join(", "),
                });
            }
            cfg.language = v;
        }
        if let Some(v) = r.string("guard")? {
            cfg.guard = GuardLevel::parse(&v).ok_or_else(|| ConfigError::Invalid {
                key: "guard".into(),
                value: v.clone(),
                allowed: GuardLevel::ALLOWED.join(", "),
            })?;
        }

        let content_t = r.table("content")?;
        let mut c = Reader {
            table: &content_t,
            prefix: "content.",
        };
        c.check_keys(&["source", "repo", "path", "auto_update"])?;
        if let Some(v) = c.string("source")? {
            cfg.content.source = match v.as_str() {
                "release" => ContentSourceKind::Release,
                "path" => ContentSourceKind::Path,
                _ => {
                    return Err(ConfigError::Invalid {
                        key: "content.source".into(),
                        value: v,
                        allowed: "release, path".into(),
                    });
                }
            };
        }
        if let Some(v) = c.string("repo")? {
            if !is_owner_repo(&v) {
                return Err(ConfigError::Invalid {
                    key: "content.repo".into(),
                    value: v,
                    allowed: "a GitHub repository as `owner/name`".into(),
                });
            }
            cfg.content.repo = v;
        }
        cfg.content.path = c.string("path")?.filter(|s| !s.is_empty());
        if let Some(v) = c.boolean("auto_update")? {
            cfg.content.auto_update = v;
        }
        if cfg.content.source == ContentSourceKind::Path && cfg.content.path.is_none() {
            return Err(ConfigError::Missing {
                key: "content.path".into(),
            });
        }

        let notify_t = r.table("notify")?;
        let mut n = Reader {
            table: &notify_t,
            prefix: "notify.",
        };
        n.check_keys(&["desktop", "github_issues", "issues_repo"])?;
        if let Some(v) = n.boolean("desktop")? {
            cfg.notify.desktop = v;
        }
        if let Some(v) = n.boolean("github_issues")? {
            cfg.notify.github_issues = v;
        }
        if let Some(v) = n.string("issues_repo")?.filter(|s| !s.is_empty()) {
            if !is_owner_repo(&v) {
                return Err(ConfigError::Invalid {
                    key: "notify.issues_repo".into(),
                    value: v,
                    allowed: "a GitHub repository as `owner/name`".into(),
                });
            }
            cfg.notify.issues_repo = Some(v);
        }

        let git_t = r.table("git")?;
        let mut g = Reader {
            table: &git_t,
            prefix: "git.",
        };
        g.check_keys(&["auto_commit"])?;
        if let Some(v) = g.boolean("auto_commit")? {
            cfg.git.auto_commit = v;
        }

        let sub_t = r.table("submission")?;
        let mut s = Reader {
            table: &sub_t,
            prefix: "submission.",
        };
        s.check_keys(&["owner", "prefix", "build_timeout"])?;
        cfg.submission.owner = s.string("owner")?.filter(|s| !s.is_empty());
        if let Some(v) = s.string("prefix")? {
            if !v
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            {
                return Err(ConfigError::Invalid {
                    key: "submission.prefix".into(),
                    value: v,
                    allowed: "letters, digits, `-`, `_` and `.`".into(),
                });
            }
            cfg.submission.prefix = v;
        }
        if let Some(v) = s.string("build_timeout")? {
            cfg.submission.build_timeout_secs = parse_duration_secs(&v)
                .filter(|s| *s > 0)
                .ok_or_else(|| ConfigError::Invalid {
                    key: "submission.build_timeout".into(),
                    value: v.clone(),
                    allowed: "a duration such as `90s`, `10m` or `1h`".into(),
                })?;
        }

        let bench_t = r.table("bench")?;
        let mut b = Reader {
            table: &bench_t,
            prefix: "bench.",
        };
        b.check_keys(&["scale"])?;
        if let Some(v) = b.float("scale")? {
            if !(v > 0.0 && v <= 100.0) {
                return Err(ConfigError::Invalid {
                    key: "bench.scale".into(),
                    value: v.to_string(),
                    allowed: "a number greater than 0 and at most 100".into(),
                });
            }
            cfg.bench.scale = v;
        }
        Ok(cfg)
    }

    /// Renders the configuration as a commented `handforge.toml`.
    pub fn to_toml(&self) -> String {
        let q = |s: &str| toml::Value::String(s.to_string()).to_string();
        let mut out = String::new();
        out.push_str(
            "# handforge workspace configuration. See `handforge help` and the README.\n\n",
        );
        out.push_str(&format!("track = {}\n", q(&self.track)));
        out.push_str(&format!("timezone = {}\n", q(&self.timezone)));
        out.push_str(&format!(
            "release_day = {}   # mon … sun\n",
            q(self.release_day.as_str())
        ));
        out.push_str(&format!(
            "release_time = {}\n",
            q(&format!(
                "{:02}:{:02}",
                self.release_time.hour(),
                self.release_time.minute()
            ))
        ));
        out.push_str(&format!("max_active = {}\n", self.max_active));
        out.push_str(&format!(
            "viewer = {}   # terminal | html | pdf\n",
            q(self.viewer.as_str())
        ));
        out.push_str(&format!("language = {}\n", q(&self.language)));
        out.push_str(&format!(
            "guard = {}   # tutor | strict | off\n",
            q(self.guard.as_str())
        ));
        out.push_str("\n[learner]\n");
        out.push_str(&format!("id = {}\n", q(&self.learner.id)));
        out.push_str(&format!("name = {}\n", q(&self.learner.name)));
        out.push_str("\n[content]\n");
        out.push_str(&format!(
            "source = {}   # release | path\n",
            q(match self.content.source {
                ContentSourceKind::Release => "release",
                ContentSourceKind::Path => "path",
            })
        ));
        out.push_str(&format!("repo = {}\n", q(&self.content.repo)));
        if let Some(p) = &self.content.path {
            out.push_str(&format!("path = {}\n", q(p)));
        }
        out.push_str(&format!("auto_update = {}\n", self.content.auto_update));
        out.push_str("\n[notify]\n");
        out.push_str(&format!("desktop = {}\n", self.notify.desktop));
        out.push_str(&format!("github_issues = {}\n", self.notify.github_issues));
        if let Some(r) = &self.notify.issues_repo {
            out.push_str(&format!("issues_repo = {}\n", q(r)));
        }
        out.push_str("\n[git]\n");
        out.push_str(&format!("auto_commit = {}\n", self.git.auto_commit));
        out.push_str("\n[submission]\n");
        out.push_str(&format!(
            "owner = {}   # GitHub owner for `handforge repo create`; empty = your gh user\n",
            q(self.submission.owner.as_deref().unwrap_or(""))
        ));
        out.push_str(&format!("prefix = {}\n", q(&self.submission.prefix)));
        out.push_str(&format!(
            "build_timeout = {}\n",
            q(&format_duration_secs(self.submission.build_timeout_secs))
        ));
        out.push_str("\n[bench]\n");
        out.push_str(&format!(
            "scale = {}   # multiply benchmark thresholds; < 1.0 for slower machines\n",
            format_float(self.bench.scale)
        ));
        out
    }

    /// The release time as `HH:MM`.
    pub fn release_time_hhmm(&self) -> String {
        format!(
            "{:02}:{:02}",
            self.release_time.hour(),
            self.release_time.minute()
        )
    }
}

/// Languages a learner may choose as their default.
pub const LANGUAGES: &[&str] = &["rust", "typescript"];

fn is_owner_repo(s: &str) -> bool {
    let mut parts = s.split('/');
    let ok = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// Parses `HH:MM` (24-hour).
pub fn parse_hhmm(s: &str) -> Option<Time> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let h: i8 = h.parse().ok()?;
    let m: i8 = m.parse().ok()?;
    Time::new(h, m, 0, 0).ok()
}

/// Parses `90s`, `10m`, `1h` or a bare number of seconds.
pub fn parse_duration_secs(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mult) = match s.chars().last()? {
        's' => (&s[..s.len() - 1], 1),
        'm' => (&s[..s.len() - 1], 60),
        'h' => (&s[..s.len() - 1], 3600),
        c if c.is_ascii_digit() => (s, 1),
        _ => return None,
    };
    num.trim().parse::<u64>().ok()?.checked_mul(mult)
}

fn format_duration_secs(secs: u64) -> String {
    if secs.is_multiple_of(3600) {
        format!("{}h", secs / 3600)
    } else if secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn format_float(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        v.to_string()
    }
}

struct Reader<'a> {
    table: &'a toml::Table,
    prefix: &'a str,
}

impl Reader<'_> {
    fn key(&self, k: &str) -> String {
        format!("{}{}", self.prefix, k)
    }

    fn check_keys(&mut self, allowed: &[&str]) -> Result<(), ConfigError> {
        for k in self.table.keys() {
            if !allowed.contains(&k.as_str()) {
                return Err(ConfigError::UnknownKey { key: self.key(k) });
            }
        }
        Ok(())
    }

    fn type_error(&self, k: &str, v: &toml::Value, expected: &str) -> ConfigError {
        ConfigError::Invalid {
            key: self.key(k),
            value: v.to_string(),
            allowed: expected.to_string(),
        }
    }

    fn string(&self, k: &str) -> Result<Option<String>, ConfigError> {
        match self.table.get(k) {
            None => Ok(None),
            Some(toml::Value::String(s)) => Ok(Some(s.clone())),
            Some(v) => Err(self.type_error(k, v, "a string")),
        }
    }

    fn integer(&self, k: &str) -> Result<Option<i64>, ConfigError> {
        match self.table.get(k) {
            None => Ok(None),
            Some(toml::Value::Integer(i)) => Ok(Some(*i)),
            Some(v) => Err(self.type_error(k, v, "an integer")),
        }
    }

    fn float(&self, k: &str) -> Result<Option<f64>, ConfigError> {
        match self.table.get(k) {
            None => Ok(None),
            Some(toml::Value::Float(f)) => Ok(Some(*f)),
            Some(toml::Value::Integer(i)) => Ok(Some(*i as f64)),
            Some(v) => Err(self.type_error(k, v, "a number")),
        }
    }

    fn boolean(&self, k: &str) -> Result<Option<bool>, ConfigError> {
        match self.table.get(k) {
            None => Ok(None),
            Some(toml::Value::Boolean(b)) => Ok(Some(*b)),
            Some(v) => Err(self.type_error(k, v, "true, false")),
        }
    }

    fn table(&self, k: &str) -> Result<toml::Table, ConfigError> {
        match self.table.get(k) {
            None => Ok(toml::Table::new()),
            Some(toml::Value::Table(t)) => Ok(t.clone()),
            Some(v) => Err(self.type_error(k, v, "a table")),
        }
    }
}

impl fmt::Display for Viewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for GuardLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learner() -> Learner {
        Learner {
            id: "lrn_01JH0000000000000000000000".into(),
            name: "Test".into(),
        }
    }

    fn defaults() -> Defaults {
        Defaults {
            timezone: "Asia/Almaty".into(),
        }
    }

    const MINIMAL: &str = "[learner]\nid = \"lrn_01JH0000000000000000000000\"\nname = \"Test\"\n";

    #[test]
    fn defaults_accepted() {
        // Scenario: Defaults accepted (workspace spec).
        let cfg = Config::parse(MINIMAL, &defaults()).unwrap();
        assert_eq!(cfg.track, "systems");
        assert_eq!(cfg.timezone, "Asia/Almaty");
        assert_eq!(cfg.release_day, Weekday::Mon);
        assert_eq!(cfg.release_time_hhmm(), "09:00");
        assert_eq!(cfg.max_active, 2);
        assert_eq!(cfg.viewer, Viewer::Terminal);
        assert_eq!(cfg.language, "rust");
        assert_eq!(cfg.guard, GuardLevel::Tutor);
        assert!(cfg.content.auto_update);
        assert!(!cfg.git.auto_commit);
        assert_eq!(cfg.submission.prefix, "handforge-");
        assert_eq!(cfg.submission.build_timeout_secs, 600);
        assert_eq!(cfg, Config::defaults(learner(), &defaults()));
    }

    #[test]
    fn flag_override_roundtrip() {
        // Scenario: Flag override — release weekday Saturday at 10:00, defaults elsewhere.
        let mut cfg = Config::defaults(learner(), &defaults());
        cfg.release_day = Weekday::Sat;
        cfg.release_time = parse_hhmm("10:00").unwrap();
        let text = cfg.to_toml();
        let back = Config::parse(&text, &defaults()).unwrap();
        assert_eq!(back.release_day, Weekday::Sat);
        assert_eq!(back.release_time_hhmm(), "10:00");
        assert_eq!(back.max_active, 2);
        assert_eq!(back, cfg);
    }

    #[test]
    fn full_roundtrip() {
        let mut cfg = Config::defaults(learner(), &defaults());
        cfg.content.source = ContentSourceKind::Path;
        cfg.content.path = Some("/tmp/content".into());
        cfg.notify.issues_repo = Some("me/handforge-workspace".into());
        cfg.submission.owner = Some("me".into());
        cfg.submission.build_timeout_secs = 90;
        cfg.bench.scale = 0.5;
        cfg.guard = GuardLevel::Strict;
        let back = Config::parse(&cfg.to_toml(), &defaults()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn invalid_weekday() {
        // Scenario: Invalid weekday.
        let text = format!("release_day = \"funday\"\n{MINIMAL}");
        let err = Config::parse(&text, &defaults()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("release_day"), "{msg}");
        assert!(msg.contains("funday"), "{msg}");
        assert!(msg.contains("mon, tue, wed, thu, fri, sat, sun"), "{msg}");
    }

    #[test]
    fn invalid_values_name_key_value_and_allowed() {
        let cases = [
            ("release_time = \"25:00\"", "release_time", "25:00"),
            ("max_active = 0", "max_active", "0"),
            ("viewer = \"browser\"", "viewer", "browser"),
            ("guard = \"paranoid\"", "guard", "paranoid"),
            ("language = \"go\"", "language", "go"),
            ("timezone = \"Mars/Olympus\"", "timezone", "Mars/Olympus"),
            ("max_active = \"two\"", "max_active", "\"two\""),
        ];
        for (line, key, value) in cases {
            let err = Config::parse(&format!("{line}\n{MINIMAL}"), &defaults()).unwrap_err();
            match &err {
                ConfigError::Invalid {
                    key: k,
                    value: v,
                    allowed,
                } => {
                    assert_eq!(k, key);
                    assert_eq!(v, value);
                    assert!(!allowed.is_empty());
                }
                other => panic!("{line}: unexpected {other:?}"),
            }
        }
        let err = Config::parse(
            &format!("{MINIMAL}\n[submission]\nbuild_timeout = \"soon\"\n"),
            &defaults(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("submission.build_timeout"));
        let err =
            Config::parse(&format!("{MINIMAL}\n[bench]\nscale = -1\n"), &defaults()).unwrap_err();
        assert!(err.to_string().contains("bench.scale"));
    }

    #[test]
    fn unknown_and_missing_keys() {
        let err = Config::parse(&format!("colour = \"red\"\n{MINIMAL}"), &defaults()).unwrap_err();
        assert_eq!(
            err,
            ConfigError::UnknownKey {
                key: "colour".into()
            }
        );
        let err = Config::parse("track = \"systems\"\n", &defaults()).unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                key: "learner.id".into()
            }
        );
        let err = Config::parse(
            &format!("{MINIMAL}\n[content]\nsource = \"path\"\n"),
            &defaults(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                key: "content.path".into()
            }
        );
        let err = Config::parse("track = [", &defaults()).unwrap_err();
        assert!(matches!(err, ConfigError::Syntax(_)));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration_secs("90s"), Some(90));
        assert_eq!(parse_duration_secs("10m"), Some(600));
        assert_eq!(parse_duration_secs("1h"), Some(3600));
        assert_eq!(parse_duration_secs("42"), Some(42));
        assert_eq!(parse_duration_secs("x"), None);
        assert_eq!(format_duration_secs(600), "10m");
        assert_eq!(format_duration_secs(90), "90s");
    }
}
