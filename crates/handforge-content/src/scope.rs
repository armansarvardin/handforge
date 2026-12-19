//! The scope gate of `handforge author gate` (design D20): an authoring pull
//! request may change only the directories of the challenges it writes and
//! add topics to `topics.toml`. It may not change a challenge's catalog
//! fields, and it may not contain reference-solution files.
//!
//! Pure: the caller collects the changed paths (from git) and the file texts.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

/// The marker every reference-solution file carries in a header comment
/// (see the `handforge-author-challenge` skill). A file in the public
/// repository that contains it fails the scope gate.
pub const REFERENCE_MARKER: &str = "HANDFORGE-REFERENCE";

/// Manifest keys the catalog fixes. Authoring keeps them unchanged.
pub const FIXED_FIELDS: &[&str] = &[
    "id",
    "title",
    "difficulty",
    "kind",
    "arc",
    "real_world_system",
];

/// Top-level files a challenge directory may contain.
const ALLOWED_FILES: &[&str] = &[
    "challenge.toml",
    "brief.md",
    "guide.md",
    "review.md",
    "bench.toml",
    "brief.pdf",
    "guide.pdf",
];
/// Top-level directories a challenge directory may contain.
const ALLOWED_DIRS: &[&str] = &["hints", "checks", "diagrams", "fixtures", "starters"];
/// Path components that name solution code.
const SOLUTION_WORDS: &[&str] = &[
    "reference",
    "references",
    "solution",
    "solutions",
    "oracle-impl",
];
/// Files that are source code or project manifests: allowed only in `starters/`.
const CODE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "go", "py", "c", "h", "cc", "cpp", "hpp", "java",
    "kt", "zig",
];
const PROJECT_FILES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "tsconfig.json",
];

/// A changed path, relative to the repository root, with `/` separators.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileChange {
    pub path: String,
    pub deleted: bool,
}

/// What the scope check needs besides the changed paths.
#[derive(Debug, Default)]
pub struct ScopeInput {
    /// The content directory (`curriculum`) and track id (`systems`).
    pub content_dir: String,
    pub track: String,
    pub changes: Vec<FileChange>,
    /// When set, the pull request must write exactly this challenge.
    pub expected: Option<String>,
    /// `challenge.toml` texts at the base, by challenge id.
    pub base_manifests: BTreeMap<String, String>,
    /// `challenge.toml` texts in the head, by challenge id.
    pub head_manifests: BTreeMap<String, String>,
    pub base_topics: Option<String>,
    pub head_topics: Option<String>,
    /// Texts of changed files that still exist (for the reference marker).
    pub head_texts: BTreeMap<String, String>,
}

/// One scope problem. Messages name paths, ids and catalog fields only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScopeProblem {
    pub rule: &'static str,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ScopeReport {
    /// The challenges the change writes.
    pub challenges: Vec<String>,
    pub problems: Vec<ScopeProblem>,
    /// A change outside the content paths: the pull request needs a maintainer.
    pub needs_maintainer: bool,
}

impl ScopeReport {
    pub fn passed(&self) -> bool {
        self.problems.is_empty()
    }
}

fn problem(rule: &'static str, path: &str, message: impl Into<String>) -> ScopeProblem {
    ScopeProblem {
        rule,
        path: path.to_string(),
        message: message.into(),
    }
}

/// Runs the scope rules.
pub fn check(input: &ScopeInput) -> ScopeReport {
    let mut report = ScopeReport::default();
    let track_dir = format!("{}/{}", input.content_dir, input.track);
    let challenges_dir = format!("{track_dir}/challenges/");
    let topics_path = format!("{track_dir}/topics.toml");
    let mut ids = BTreeSet::new();
    let mut topics_changed = false;

    for c in &input.changes {
        if c.path == topics_path {
            topics_changed = true;
            continue;
        }
        let Some(rest) = c.path.strip_prefix(&challenges_dir) else {
            report.needs_maintainer = true;
            report.problems.push(problem(
                "outside-scope",
                &c.path,
                format!(
                    "`{}` is outside the paths an authoring change may touch (the challenge directories it writes and {topics_path})",
                    c.path
                ),
            ));
            continue;
        };
        let mut parts = rest.split('/');
        let id = parts.next().unwrap_or_default().to_string();
        let inner: Vec<&str> = parts.collect();
        ids.insert(id.clone());
        if inner.is_empty() {
            continue;
        }
        check_path(&id, &inner, c, input, &mut report);
    }

    if let Some(expected) = &input.expected {
        for id in &ids {
            if id != expected {
                report.problems.push(problem(
                    "other-challenge",
                    &format!("{challenges_dir}{id}"),
                    format!("this change writes `{expected}`, but it also changes `{id}`"),
                ));
            }
        }
    }

    for id in &ids {
        let path = format!("{challenges_dir}{id}/challenge.toml");
        let Some(base) = input.base_manifests.get(id) else {
            report.problems.push(problem(
                "not-in-catalog",
                &path,
                format!("`{id}` has no catalog entry at the base; authoring writes planned catalog entries only"),
            ));
            continue;
        };
        let Some(head) = input.head_manifests.get(id) else {
            report.problems.push(problem(
                "manifest-removed",
                &path,
                format!("the manifest of `{id}` was removed"),
            ));
            continue;
        };
        check_manifest(id, &path, base, head, &mut report);
    }

    if topics_changed {
        check_topics(&topics_path, input, &mut report);
    }
    report.challenges = ids.into_iter().collect();
    report
}

fn check_path(
    id: &str,
    inner: &[&str],
    c: &FileChange,
    input: &ScopeInput,
    report: &mut ScopeReport,
) {
    let top = inner[0];
    let file_name = inner[inner.len() - 1];
    if inner.len() == 1 {
        if !ALLOWED_FILES.contains(&top) {
            report.problems.push(problem(
                "unexpected-path",
                &c.path,
                format!(
                    "`{top}` is not part of a challenge package (allowed: {}, and the directories {})",
                    ALLOWED_FILES.join(", "),
                    ALLOWED_DIRS.iter().map(|d| format!("{d}/")).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    } else if !ALLOWED_DIRS.contains(&top) {
        report.problems.push(problem(
            "unexpected-path",
            &c.path,
            format!("`{top}/` is not part of a challenge package in `{id}`"),
        ));
    }
    if inner
        .iter()
        .any(|p| SOLUTION_WORDS.contains(&p.to_ascii_lowercase().as_str()))
    {
        report.problems.push(problem(
            "reference-solution",
            &c.path,
            "the path names a reference solution; reference code lives only in the private handforge-reference repository",
        ));
        return;
    }
    if c.deleted {
        return;
    }
    let ext = file_name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let is_code = CODE_EXTENSIONS.contains(&ext) || PROJECT_FILES.contains(&file_name);
    if is_code && top != "starters" {
        report.problems.push(problem(
            "reference-solution",
            &c.path,
            "source code outside `starters/`; reference code lives only in the private handforge-reference repository",
        ));
    } else if let Some(text) = input.head_texts.get(&c.path)
        && text.contains(REFERENCE_MARKER)
    {
        report.problems.push(problem(
            "reference-solution",
            &c.path,
            format!(
                "the file carries the `{REFERENCE_MARKER}` marker of a reference-solution file"
            ),
        ));
    }
}

fn check_manifest(id: &str, path: &str, base: &str, head: &str, report: &mut ScopeReport) {
    let (Ok(base), Ok(head)) = (
        toml::from_str::<toml::Table>(base),
        toml::from_str::<toml::Table>(head),
    ) else {
        report.problems.push(problem(
            "manifest-invalid",
            path,
            format!("the manifest of `{id}` is not valid TOML; `author lint` explains why"),
        ));
        return;
    };
    for key in FIXED_FIELDS {
        let (b, h) = (base.get(*key), head.get(*key));
        if b != h {
            let show =
                |v: Option<&toml::Value>| v.map_or("(missing)".to_string(), |v| v.to_string());
            report.problems.push(problem(
                "fixed-field",
                path,
                format!(
                    "`{key}` of `{id}` changed from {} to {}; catalog fields are fixed",
                    show(b),
                    show(h)
                ),
            ));
        }
    }
    let status = |t: &toml::Table| t.get("status").and_then(|v| v.as_str()).map(str::to_owned);
    match status(&base).as_deref() {
        Some("planned") | Some("ready") => {}
        other => report.problems.push(problem(
            "not-writable",
            path,
            format!(
                "`{id}` is {} at the base; authoring writes planned challenges and revises ready ones",
                other.unwrap_or("of unknown status")
            ),
        )),
    }
    if status(&head).as_deref() != Some("ready") {
        report.problems.push(problem(
            "status",
            path,
            format!("set `status = \"ready\"` in the manifest of `{id}`"),
        ));
    }
}

fn check_topics(path: &str, input: &ScopeInput, report: &mut ScopeReport) {
    let parse = |s: &Option<String>| -> Option<BTreeMap<String, (String, String)>> {
        let t: toml::Table = toml::from_str(s.as_deref()?).ok()?;
        let topics = t.get("topic")?.as_array()?;
        Some(
            topics
                .iter()
                .filter_map(|x| {
                    let x = x.as_table()?;
                    let g = |k: &str| {
                        x.get(k)
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string()
                    };
                    Some((g("id"), (g("name"), g("skill_area"))))
                })
                .collect(),
        )
    };
    let (Some(base), Some(head)) = (parse(&input.base_topics), parse(&input.head_topics)) else {
        report.problems.push(problem(
            "topics-invalid",
            path,
            "topics.toml no longer parses as a list of [[topic]] tables",
        ));
        return;
    };
    for (id, entry) in &base {
        match head.get(id) {
            None => report.problems.push(problem(
                "topic-removed",
                path,
                format!("topic `{id}` was removed; topics may only be added"),
            )),
            Some(h) if h != entry => report.problems.push(problem(
                "topic-changed",
                path,
                format!("topic `{id}` was changed; topics may only be added"),
            )),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "schema = 1\nid = \"toy\"\ntitle = \"Build a toy\"\nstatus = \"planned\"\ndifficulty = 2\nkind = \"systems\"\nreal_world_system = \"X\"\n";
    const TOPICS: &str =
        "schema = 1\n\n[[topic]]\nid = \"a/b\"\nname = \"B\"\nskill_area = \"performance\"\n";

    fn change(path: &str) -> FileChange {
        FileChange {
            path: path.to_string(),
            deleted: false,
        }
    }

    fn input(paths: &[&str], head: &str) -> ScopeInput {
        ScopeInput {
            content_dir: "curriculum".into(),
            track: "systems".into(),
            changes: paths.iter().map(|p| change(p)).collect(),
            expected: None,
            base_manifests: [("toy".to_string(), BASE.to_string())].into(),
            head_manifests: [("toy".to_string(), head.to_string())].into(),
            base_topics: Some(TOPICS.into()),
            head_topics: Some(TOPICS.into()),
            head_texts: BTreeMap::new(),
        }
    }

    fn ready() -> String {
        BASE.replace("planned", "ready")
    }

    fn rules(r: &ScopeReport) -> Vec<&str> {
        r.problems.iter().map(|p| p.rule).collect()
    }

    const D: &str = "curriculum/systems/challenges/toy";

    #[test]
    fn a_complete_package_passes() {
        let paths = [
            format!("{D}/challenge.toml"),
            format!("{D}/brief.md"),
            format!("{D}/hints/m1-1.md"),
            format!("{D}/checks/m1.toml"),
            format!("{D}/diagrams/arch.svg"),
            format!("{D}/starters/rust/src/main.rs"),
            format!("{D}/starters/rust/Cargo.toml"),
            format!("{D}/fixtures/input.json"),
            "curriculum/systems/topics.toml".to_string(),
        ];
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut i = input(&paths, &ready());
        i.head_topics = Some(format!(
            "{TOPICS}\n[[topic]]\nid = \"a/c\"\nname = \"C\"\nskill_area = \"performance\"\n"
        ));
        let r = check(&i);
        assert!(r.passed(), "{:?}", r.problems);
        assert_eq!(r.challenges, ["toy"]);
        assert!(!r.needs_maintainer);
    }

    #[test]
    fn agent_changes_the_difficulty() {
        // Scenario: Agent changes the difficulty.
        let r = check(&input(
            &[&format!("{D}/challenge.toml")],
            &ready().replace("difficulty = 2", "difficulty = 3"),
        ));
        assert_eq!(rules(&r), ["fixed-field"]);
        assert!(
            r.problems[0]
                .message
                .contains("`difficulty` of `toy` changed from 2 to 3")
        );
        let r = check(&input(
            &[&format!("{D}/challenge.toml")],
            &ready().replace("Build a toy", "Build a big toy"),
        ));
        assert_eq!(rules(&r), ["fixed-field"]);
    }

    #[test]
    fn agent_edits_a_lint_rule() {
        // Scenario: Agent edits a lint rule.
        let r = check(&input(
            &[
                &format!("{D}/challenge.toml"),
                "crates/handforge-content/src/lint/docs.rs",
                ".github/workflows/ci.yml",
            ],
            &ready(),
        ));
        assert_eq!(rules(&r), ["outside-scope", "outside-scope"]);
        assert!(r.needs_maintainer);
        let r = check(&input(&["curriculum/pipeline.toml"], &ready()));
        assert!(r.needs_maintainer, "pipeline configuration is out of scope");
    }

    #[test]
    fn reference_code_in_the_public_pull_request() {
        // Scenario: Reference code in the public pull request.
        for p in [
            format!("{D}/reference/src/main.rs"),
            format!("{D}/fixtures/solution.rs"),
            format!("{D}/checks/Cargo.toml"),
            format!("{D}/starters/rust/solution/lib.rs"),
        ] {
            let r = check(&input(&[&format!("{D}/challenge.toml"), &p], &ready()));
            assert!(
                rules(&r).contains(&"reference-solution"),
                "{p}: {:?}",
                r.problems
            );
        }
        let mut i = input(&[&format!("{D}/starters/rust/src/main.rs")], &ready());
        i.head_texts.insert(
            format!("{D}/starters/rust/src/main.rs"),
            format!("// {REFERENCE_MARKER}: toy\nfn main() {{}}\n"),
        );
        assert_eq!(rules(&check(&i)), ["reference-solution"]);
    }

    #[test]
    fn unexpected_files_and_other_challenges() {
        let r = check(&input(
            &[&format!("{D}/notes.txt"), &format!("{D}/scratch/x.md")],
            &ready(),
        ));
        assert_eq!(rules(&r), ["unexpected-path", "unexpected-path"]);
        let mut i = input(
            &[
                &format!("{D}/brief.md"),
                "curriculum/systems/challenges/other/brief.md",
            ],
            &ready(),
        );
        i.expected = Some("toy".into());
        let r = check(&i);
        assert!(rules(&r).contains(&"other-challenge"));
        assert!(
            rules(&r).contains(&"not-in-catalog"),
            "`other` has no base manifest"
        );
    }

    #[test]
    fn status_must_become_ready_and_base_must_be_writable() {
        let r = check(&input(&[&format!("{D}/brief.md")], BASE));
        assert_eq!(rules(&r), ["status"]);
        let mut i = input(&[&format!("{D}/brief.md")], &ready());
        i.base_manifests
            .insert("toy".into(), BASE.replace("planned", "draft"));
        assert_eq!(rules(&check(&i)), ["not-writable"]);
    }

    #[test]
    fn topics_may_only_be_added() {
        let mut i = input(&["curriculum/systems/topics.toml"], &ready());
        i.head_topics = Some(TOPICS.replace("name = \"B\"", "name = \"Bee\""));
        assert_eq!(rules(&check(&i)), ["topic-changed"]);
        i.head_topics = Some("schema = 1\n".into());
        assert_eq!(rules(&check(&i)), ["topics-invalid"]);
        i.head_topics = Some(
            "schema = 1\n\n[[topic]]\nid = \"z/z\"\nname = \"Z\"\nskill_area = \"performance\"\n"
                .into(),
        );
        assert_eq!(rules(&check(&i)), ["topic-removed"]);
    }
}

// content-gates scope test: this pull request must fail the scope gate.
