//! Loading a track, its topic taxonomy and its challenges from a content root.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use handforge_core::model::{ChallengeManifest, Status, Tier, TopicsManifest, TrackManifest};

use crate::lint::{Finding, Severity, rule};

/// One challenge package on disk.
#[derive(Debug, Clone)]
pub struct LoadedChallenge {
    pub dir: PathBuf,
    pub manifest: ChallengeManifest,
    /// The raw `challenge.toml`, for line lookups.
    pub manifest_text: String,
}

impl LoadedChallenge {
    pub fn manifest_path(&self) -> PathBuf {
        self.dir.join("challenge.toml")
    }

    /// The 1-based line of `key = …` in `challenge.toml`, if present.
    pub fn line_of(&self, key: &str) -> Option<usize> {
        line_of_key(&self.manifest_text, key)
    }

    pub fn read(&self, rel: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(rel)).ok()
    }
}

/// A loaded track. Loading never fails outright: problems become findings.
#[derive(Debug, Clone)]
pub struct LoadedTrack {
    pub root: PathBuf,
    pub track: Option<TrackManifest>,
    pub topics: Option<TopicsManifest>,
    /// Every challenge directory whose manifest parsed, sorted by directory name.
    pub challenges: Vec<LoadedChallenge>,
    pub findings: Vec<Finding>,
}

impl LoadedTrack {
    /// A challenge by id (the first directory declaring it).
    pub fn get(&self, id: &str) -> Option<&LoadedChallenge> {
        self.challenges.iter().find(|c| c.manifest.id == id)
    }

    /// Challenges in track order with their tier. Ids without a directory are skipped.
    pub fn ordered(&self) -> Vec<(&LoadedChallenge, &Tier)> {
        let Some(track) = &self.track else {
            return vec![];
        };
        track
            .ordered_ids()
            .into_iter()
            .filter_map(|(id, tier)| self.get(id).map(|c| (c, tier)))
            .collect()
    }

    /// The challenge ids in track order (including ids without a directory).
    pub fn order(&self) -> Vec<String> {
        self.track
            .as_ref()
            .map(|t| {
                t.ordered_ids()
                    .into_iter()
                    .map(|(id, _)| id.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 1-based week number of a challenge in track order.
    pub fn week_of(&self, id: &str) -> Option<usize> {
        self.order().iter().position(|c| c == id).map(|i| i + 1)
    }

    pub fn status_of(&self, id: &str) -> Option<Status> {
        self.get(id).map(|c| c.manifest.status)
    }

    /// The challenges of an arc, ordered by part.
    pub fn arc_parts(&self, arc: &str) -> Vec<&LoadedChallenge> {
        let mut parts: Vec<&LoadedChallenge> = self
            .challenges
            .iter()
            .filter(|c| c.manifest.arc.as_ref().is_some_and(|a| a.id == arc))
            .collect();
        parts.sort_by_key(|c| c.manifest.arc.as_ref().map(|a| a.part));
        parts
    }

    /// True when the track loaded without any error-level loading finding.
    pub fn is_usable(&self) -> bool {
        self.track.is_some()
            && !self
                .findings
                .iter()
                .any(|f| f.severity == Severity::Error && f.rule == "track/missing")
    }
}

fn finding(id: &'static str, path: &Path, line: Option<usize>, message: String) -> Finding {
    Finding {
        rule: rule(id).id,
        severity: crate::lint::severity(id, None),
        path: path.to_path_buf(),
        line,
        message,
    }
}

/// Extracts the line number of a TOML parse error.
fn toml_error_line(text: &str, err: &toml::de::Error) -> Option<usize> {
    err.span()
        .map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1)
}

/// Loads the track at `root`.
pub fn load_track(root: &Path) -> LoadedTrack {
    let root = root.to_path_buf();
    let mut findings = Vec::new();
    let track_path = root.join("track.toml");
    let track = match fs::read_to_string(&track_path) {
        Err(e) => {
            findings.push(finding(
                "track/missing",
                &track_path,
                None,
                format!("cannot read track.toml: {e}"),
            ));
            None
        }
        Ok(text) => match toml::from_str::<TrackManifest>(&text) {
            Ok(t) => Some(t),
            Err(e) => {
                findings.push(finding(
                    "track/missing",
                    &track_path,
                    toml_error_line(&text, &e),
                    format!("track.toml is invalid: {}", first_line(&e.to_string())),
                ));
                None
            }
        },
    };
    let topics_path = root.join("topics.toml");
    let topics = match fs::read_to_string(&topics_path) {
        Err(e) => {
            findings.push(finding(
                "topics/missing",
                &topics_path,
                None,
                format!("cannot read topics.toml: {e}"),
            ));
            None
        }
        Ok(text) => match toml::from_str::<TopicsManifest>(&text) {
            Ok(t) => Some(t),
            Err(e) => {
                findings.push(finding(
                    "topics/missing",
                    &topics_path,
                    toml_error_line(&text, &e),
                    format!("topics.toml is invalid: {}", first_line(&e.to_string())),
                ));
                None
            }
        },
    };

    let mut challenges = Vec::new();
    let dir = root.join("challenges");
    let mut entries: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    for d in entries {
        match load_challenge(&d) {
            Ok(c) => challenges.push(c),
            Err(f) => findings.push(f),
        }
    }
    LoadedTrack {
        root,
        track,
        topics,
        challenges,
        findings,
    }
}

/// Loads one challenge directory.
pub fn load_challenge(dir: &Path) -> Result<LoadedChallenge, Finding> {
    let path = dir.join("challenge.toml");
    let text = fs::read_to_string(&path).map_err(|e| {
        finding(
            "manifest/invalid",
            &path,
            None,
            format!("cannot read challenge.toml: {e}"),
        )
    })?;
    let manifest: ChallengeManifest = toml::from_str(&text).map_err(|e| {
        finding(
            "manifest/invalid",
            &path,
            toml_error_line(&text, &e),
            format!("challenge.toml is invalid: {}", first_line(&e.to_string())),
        )
    })?;
    Ok(LoadedChallenge {
        dir: dir.to_path_buf(),
        manifest,
        manifest_text: text,
    })
}

fn first_line(s: &str) -> String {
    // toml errors are multi-line with a snippet; keep the message part.
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines
        .iter()
        .rev()
        .find(|l| {
            !l.starts_with('|')
                && !l.starts_with("-->")
                && !l.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
        .map(|s| s.to_string())
        .unwrap_or_else(|| s.to_string())
}

/// The 1-based line of `key =` at the start of a line in TOML text.
pub fn line_of_key(text: &str, key: &str) -> Option<usize> {
    text.lines()
        .position(|l| {
            let t = l.trim_start();
            t.strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        })
        .map(|i| i + 1)
}

/// Counts challenges per directory id, for duplicate detection.
pub fn ids_to_dirs(loaded: &LoadedTrack) -> BTreeMap<&str, Vec<&Path>> {
    let mut m: BTreeMap<&str, Vec<&Path>> = BTreeMap::new();
    for c in &loaded.challenges {
        m.entry(c.manifest.id.as_str())
            .or_default()
            .push(c.dir.as_path());
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    const PLANNED: &str = "schema = 1\nid = \"{id}\"\ntitle = \"T\"\nstatus = \"planned\"\ndifficulty = 1\nkind = \"systems\"\nskill_areas = [\"system-design\"]\n";

    fn fixture() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        write(
            r,
            "track.toml",
            "schema = 1\nid = \"systems\"\ntitle = \"S\"\n[[tier]]\nid = \"t1\"\ntitle = \"Tier 1\"\nchallenges = [\"a\", \"b\"]\n[[tier]]\nid = \"t2\"\ntitle = \"Tier 2\"\nchallenges = [\"dns-resolver\"]\n",
        );
        write(r, "topics.toml", "schema = 1\n");
        write(
            r,
            "challenges/a/challenge.toml",
            &PLANNED.replace("{id}", "a"),
        );
        write(
            r,
            "challenges/b/challenge.toml",
            &PLANNED.replace("{id}", "b").replace(
                "status = \"planned\"",
                "status = \"planned\"\narc = { id = \"x\", part = 1 }",
            ),
        );
        t
    }

    #[test]
    fn loads_fixture_track() {
        let t = fixture();
        let l = load_track(t.path());
        assert!(l.is_usable());
        assert_eq!(l.challenges.len(), 2);
        assert_eq!(l.order(), ["a", "b", "dns-resolver"]);
        assert_eq!(l.ordered().len(), 2);
        assert_eq!(l.ordered()[1].1.id, "t1");
        assert_eq!(l.week_of("b"), Some(2));
        assert_eq!(l.arc_parts("x").len(), 1);
        assert_eq!(l.get("a").unwrap().line_of("difficulty"), Some(5));
    }

    #[test]
    fn missing_challenge_directory_is_reported_by_lint() {
        let t = fixture();
        let report = crate::lint::lint_track_dir(t.path(), &Default::default());
        let f = report
            .findings
            .iter()
            .find(|f| f.rule == "track/missing-challenge")
            .expect("finding");
        assert!(f.message.contains("dns-resolver"), "{}", f.message);
        assert!(f.message.contains("Tier 2"), "{}", f.message);
        assert_eq!(f.severity, Severity::Error);
    }

    #[test]
    fn invalid_manifest_has_a_line() {
        let t = fixture();
        write(
            t.path(),
            "challenges/c/challenge.toml",
            "schema = 1\nid = \"c\"\ntitle = 5\n",
        );
        let l = load_track(t.path());
        let f = l
            .findings
            .iter()
            .find(|f| f.rule == "manifest/invalid")
            .unwrap();
        assert_eq!(f.line, Some(3));
    }

    #[test]
    fn missing_track_file() {
        let t = tempfile::tempdir().unwrap();
        let l = load_track(t.path());
        assert!(!l.is_usable());
        assert!(l.findings.iter().any(|f| f.rule == "track/missing"));
    }
}
