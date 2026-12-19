//! AI guardrails (design D11): the guard and notice files for each guard
//! level, installing and restoring them, checking their integrity, and the
//! Claude Code hook ([`hook`]).
//!
//! Every file is rendered from a template in `templates/guard/`, and the
//! tutor (or strict) policy text is shared by all agent instruction files.
//! `llms.txt` is a notice and is installed at every level, including `off`;
//! everything else is a guard file and is installed only for `tutor` and
//! `strict`. These guardrails are a commitment device, not security.

pub mod hook;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use handforge_content::bundle::sha256_hex;
use handforge_core::config::GuardLevel;
use handforge_core::ports::Vcs;
use handforge_core::progress::Progress;
use serde::Serialize;

use crate::git::Git;
use crate::marker::{MARKER_FILE, Marker};
use crate::workspace::Workspace;

const POLICY_TUTOR: &str = include_str!("../../../../templates/guard/policy-tutor.md");
const POLICY_STRICT: &str = include_str!("../../../../templates/guard/policy-strict.md");
const INSTRUCTIONS: &str = include_str!("../../../../templates/guard/instructions.md");
const CURSOR_RULE: &str = include_str!("../../../../templates/guard/cursor-rule.mdc");
const LLMS_WORKSPACE: &str = include_str!("../../../../templates/guard/llms-workspace.txt");
const LLMS_CHALLENGE: &str = include_str!("../../../../templates/guard/llms-challenge.txt");
const CLAUDE_WORKSPACE_TUTOR: &str =
    include_str!("../../../../templates/guard/claude-settings-workspace-tutor.json");
const CLAUDE_WORKSPACE_STRICT: &str =
    include_str!("../../../../templates/guard/claude-settings-workspace-strict.json");
const CLAUDE_CHALLENGE_TUTOR: &str =
    include_str!("../../../../templates/guard/claude-settings-challenge-tutor.json");
const CLAUDE_CHALLENGE_STRICT: &str =
    include_str!("../../../../templates/guard/claude-settings-challenge-strict.json");
const VSCODE: &str = include_str!("../../../../templates/guard/vscode-settings.json");
const ZED: &str = include_str!("../../../../templates/guard/zed-settings.json");
const LAZY_LUA: &str = include_str!("../../../../templates/guard/lazy.lua");
const NVIM_LUA: &str = include_str!("../../../../templates/guard/nvim.lua");
const IGNORE_WORKSPACE: &str = include_str!("../../../../templates/guard/ignore-workspace");
const IGNORE_CHALLENGE: &str = include_str!("../../../../templates/guard/ignore-challenge");

/// The notice file installed at every guard level.
pub const LLMS_TXT: &str = "llms.txt";

/// The agent instruction files, all stating the policy.
pub const INSTRUCTION_FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    ".github/copilot-instructions.md",
    ".cursor/rules/handforge.mdc",
];

/// The AI ignore files added by the `strict` level.
pub const IGNORE_FILES: &[&str] = &[
    ".cursorignore",
    ".aiexclude",
    ".geminiignore",
    ".codeiumignore",
    ".aiderignore",
];

/// Where a set of guard files is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope<'a> {
    /// The workspace root.
    Workspace,
    /// A challenge repository, named by its challenge (or arc) id.
    Challenge { name: &'a str },
}

/// Replaces every `{{key}}` in a template.
fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// The policy text for a level and scope (`off` has none).
pub fn policy(level: GuardLevel, scope: Scope<'_>) -> Option<String> {
    let template = match level {
        GuardLevel::Tutor => POLICY_TUTOR,
        GuardLevel::Strict => POLICY_STRICT,
        GuardLevel::Off => return None,
    };
    let subject = match scope {
        Scope::Workspace => "This workspace",
        Scope::Challenge { .. } => "This repository",
    };
    Some(
        render(template, &[("scope", subject)])
            .trim_end()
            .to_string(),
    )
}

/// Every file handforge expects at `scope` for `level`: `(relative path, contents)`.
pub fn files(level: GuardLevel, scope: Scope<'_>) -> Vec<(String, String)> {
    let llms = match scope {
        Scope::Workspace => LLMS_WORKSPACE.to_string(),
        Scope::Challenge { name } => render(LLMS_CHALLENGE, &[("id", name)]),
    };
    let mut out = vec![(LLMS_TXT.to_string(), llms)];
    let Some(policy) = policy(level, scope) else {
        return out;
    };
    let installed_by = match scope {
        Scope::Workspace => " (`handforge guard install` restores it)",
        Scope::Challenge { .. } => " (`handforge repo guard` restores it)",
    };
    let titles = [
        ("AGENTS.md", "Agent instructions"),
        ("CLAUDE.md", "CLAUDE.md"),
        ("GEMINI.md", "GEMINI.md"),
        (".github/copilot-instructions.md", "Copilot instructions"),
    ];
    for (path, title) in titles {
        out.push((
            path.to_string(),
            render(
                INSTRUCTIONS,
                &[
                    ("title", title),
                    ("policy", &policy),
                    ("installed_by", installed_by),
                ],
            ),
        ));
    }
    out.push((
        ".cursor/rules/handforge.mdc".to_string(),
        render(
            CURSOR_RULE,
            &[
                ("level", level.as_str()),
                ("policy", &policy),
                ("installed_by", installed_by),
            ],
        ),
    ));
    let claude = match (scope, level) {
        (Scope::Workspace, GuardLevel::Strict) => CLAUDE_WORKSPACE_STRICT,
        (Scope::Workspace, _) => CLAUDE_WORKSPACE_TUTOR,
        (Scope::Challenge { .. }, GuardLevel::Strict) => CLAUDE_CHALLENGE_STRICT,
        (Scope::Challenge { .. }, _) => CLAUDE_CHALLENGE_TUTOR,
    };
    out.push((".claude/settings.json".to_string(), claude.to_string()));
    out.push((".vscode/settings.json".to_string(), VSCODE.to_string()));
    out.push((".zed/settings.json".to_string(), ZED.to_string()));
    out.push((".lazy.lua".to_string(), LAZY_LUA.to_string()));
    out.push((".nvim.lua".to_string(), NVIM_LUA.to_string()));
    if level == GuardLevel::Strict {
        let ignore = match scope {
            Scope::Workspace => IGNORE_WORKSPACE,
            Scope::Challenge { .. } => IGNORE_CHALLENGE,
        };
        for path in IGNORE_FILES {
            out.push(((*path).to_string(), ignore.to_string()));
        }
    }
    out
}

/// Guard and notice files for the workspace root.
pub fn workspace_files(level: GuardLevel) -> Vec<(String, String)> {
    files(level, Scope::Workspace)
}

/// Guard and notice files for a challenge repository named `name` (see
/// [`repo_name`]). They are committed in the repository's initial commit, so
/// they travel with the public repository.
pub fn challenge_files(level: GuardLevel, name: &str) -> Vec<(String, String)> {
    files(level, Scope::Challenge { name })
}

/// The name a challenge repository's notice uses: the arc id for an arc
/// repository (shared by every part), else the challenge id.
pub fn repo_name(marker: &Marker) -> &str {
    marker.arc.as_deref().unwrap_or(&marker.challenge)
}

/// Every path handforge may have installed at `scope`, at any level.
fn all_paths(scope: Scope<'_>) -> Vec<String> {
    let mut paths: Vec<String> = files(GuardLevel::Strict, scope)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    paths.sort();
    paths
}

/// True if `text` is exactly what some level renders for `path` at `scope`,
/// meaning the file is handforge's own and unmodified.
fn is_pristine(path: &str, text: &str, scope: Scope<'_>) -> bool {
    [GuardLevel::Tutor, GuardLevel::Strict, GuardLevel::Off]
        .iter()
        .flat_map(|l| files(*l, scope))
        .any(|(p, t)| p == path && t == text)
}

// ---------------------------------------------------------------------------------------------
// Integrity.

/// The state of one expected file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Ok,
    Missing,
    Modified,
}

impl FileState {
    pub fn as_str(self) -> &'static str {
        match self {
            FileState::Ok => "ok",
            FileState::Missing => "missing",
            FileState::Modified => "modified",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileStatus {
    /// Relative to the location's directory.
    pub path: String,
    pub state: FileState,
    /// SHA-256 of the expected contents.
    pub expected_sha256: String,
    /// SHA-256 of the file on disk, when it exists.
    pub actual_sha256: Option<String>,
}

/// One checked directory: the workspace or a challenge repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Location {
    /// `workspace` or `challenge`.
    pub kind: &'static str,
    /// The directory, relative to the workspace when inside it.
    pub dir: String,
    /// The challenge id, for a challenge repository.
    pub challenge: Option<String>,
    pub files: Vec<FileStatus>,
}

impl Location {
    pub fn problems(&self) -> impl Iterator<Item = &FileStatus> {
        self.files.iter().filter(|f| f.state != FileState::Ok)
    }

    /// `dir/path` for display (just `path` for the workspace).
    pub fn display(&self, file: &FileStatus) -> String {
        if self.kind == "workspace" {
            file.path.clone()
        } else {
            format!("{}/{}", self.dir, file.path)
        }
    }
}

/// Guard integrity of the workspace and every challenge repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntegrityReport {
    pub level: &'static str,
    pub ok: bool,
    pub locations: Vec<Location>,
}

impl IntegrityReport {
    /// Every missing or modified file, as `path (state)`.
    pub fn problems(&self) -> Vec<String> {
        self.locations
            .iter()
            .flat_map(|l| {
                l.problems()
                    .map(move |f| format!("{} ({})", l.display(f), f.state.as_str()))
            })
            .collect()
    }

    /// The status-line form: `guard: tutor ✓`, `guard: off` or `guard: strict ✗`.
    pub fn status_line(&self) -> String {
        match (self.level, self.ok) {
            ("off", true) => "guard: off".to_string(),
            ("off", false) => "guard: off ✗".to_string(),
            (level, true) => format!("guard: {level} ✓"),
            (level, false) => format!("guard: {level} ✗"),
        }
    }

    /// The warning for status and doctor, naming every file and how to
    /// restore it; `None` when everything is intact.
    pub fn warning(&self) -> Option<String> {
        if self.ok {
            return None;
        }
        let mut fixes = Vec::new();
        if self
            .locations
            .iter()
            .any(|l| l.kind == "workspace" && l.problems().next().is_some())
        {
            fixes.push("`handforge guard install` restores the workspace files".to_string());
        }
        let repos: Vec<&str> = self
            .locations
            .iter()
            .filter(|l| l.kind == "challenge" && l.problems().next().is_some())
            .map(|l| l.dir.as_str())
            .collect();
        if !repos.is_empty() {
            fixes.push(format!(
                "`handforge repo guard` in {} restores the challenge repository files",
                repos.join(", ")
            ));
        }
        Some(format!(
            "guard files missing or modified: {}; {}",
            self.problems().join(", "),
            fixes.join("; ")
        ))
    }
}

/// Compares the files in `dir` with `expected`.
pub fn check_dir(dir: &Path, expected: &[(String, String)]) -> Vec<FileStatus> {
    expected
        .iter()
        .map(|(path, text)| {
            let expected_sha256 = sha256_hex(text.as_bytes());
            let actual_sha256 = fs::read(dir.join(path)).ok().map(|b| sha256_hex(&b));
            let state = match &actual_sha256 {
                None => FileState::Missing,
                Some(sha) if *sha == expected_sha256 => FileState::Ok,
                Some(_) => FileState::Modified,
            };
            FileStatus {
                path: path.clone(),
                state,
                expected_sha256,
                actual_sha256,
            }
        })
        .collect()
}

/// The challenge repositories of a workspace: the started challenges'
/// directories (arc parts share one), with the challenge id and the
/// repository's notice name.
pub fn challenge_repos(ws: &Workspace, progress: &Progress) -> Vec<(PathBuf, String, String)> {
    let mut out: Vec<(PathBuf, String, String)> = Vec::new();
    for c in &progress.challenges {
        let Some(started) = &c.started else { continue };
        let dir = ws.root.join(&started.dir);
        if out.iter().any(|(d, _, _)| *d == dir) || !dir.is_dir() {
            continue;
        }
        let (id, name) = match Marker::read(&dir) {
            Some(m) => (m.challenge.clone(), repo_name(&m).to_string()),
            None => (c.id.clone(), c.id.clone()),
        };
        out.push((dir, id, name));
    }
    out
}

/// Checks the workspace and every challenge repository against the
/// configured level.
pub fn integrity(ws: &Workspace, progress: &Progress) -> IntegrityReport {
    let level = ws.config.guard;
    let mut locations = vec![Location {
        kind: "workspace",
        dir: ".".to_string(),
        challenge: None,
        files: check_dir(&ws.root, &workspace_files(level)),
    }];
    for (dir, id, name) in challenge_repos(ws, progress) {
        locations.push(Location {
            kind: "challenge",
            dir: ws.rel(&dir),
            challenge: Some(id),
            files: check_dir(&dir, &challenge_files(level, &name)),
        });
    }
    let ok = locations.iter().all(|l| l.problems().next().is_none());
    IntegrityReport {
        level: level.as_str(),
        ok,
        locations,
    }
}

// ---------------------------------------------------------------------------------------------
// Installing.

/// What an install changed, as paths relative to the directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Files written because they were missing or modified.
    pub written: Vec<String>,
    /// handforge's own files removed because the level no longer uses them.
    pub removed: Vec<String>,
    /// Files the level no longer uses, kept because they were edited.
    pub kept: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.written.is_empty() && self.removed.is_empty()
    }
}

/// Writes every file `level` expects at `scope` that is missing or
/// modified, and removes handforge's unmodified files that the level no
/// longer uses (for example the ignore files when leaving `strict`, or the
/// guard files when switching to `off`).
pub fn install(dir: &Path, level: GuardLevel, scope: Scope<'_>) -> Result<Changes> {
    let expected = files(level, scope);
    let mut changes = Changes::default();
    for (path, text) in &expected {
        let target = dir.join(path);
        if fs::read(&target).ok().as_deref() == Some(text.as_bytes()) {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, text).with_context(|| format!("cannot write {}", target.display()))?;
        changes.written.push(path.clone());
    }
    for path in all_paths(scope) {
        if expected.iter().any(|(p, _)| *p == path) {
            continue;
        }
        let target = dir.join(&path);
        let Ok(text) = fs::read_to_string(&target) else {
            continue;
        };
        if is_pristine(&path, &text, scope) {
            fs::remove_file(&target)
                .with_context(|| format!("cannot remove {}", target.display()))?;
            remove_empty_parents(dir, &target);
            changes.removed.push(path);
        } else {
            changes.kept.push(path);
        }
    }
    Ok(changes)
}

/// Removes now-empty directories between `file` and `root` (such as
/// `.cursor/rules/`).
fn remove_empty_parents(root: &Path, file: &Path) {
    let mut cur = file.parent();
    while let Some(d) = cur {
        if d == root || !d.starts_with(root) || fs::remove_dir(d).is_err() {
            break;
        }
        cur = d.parent();
    }
}

/// Commits the changed files in `dir` if it is a git repository. Returns
/// whether a commit was attempted.
pub fn commit(dir: &Path, changes: &Changes, message: &str) -> Result<bool> {
    if changes.is_empty() || !Git::is_repo(dir) {
        return Ok(false);
    }
    // A removed file can only be staged if git tracked it.
    let paths: Vec<PathBuf> = changes
        .written
        .iter()
        .chain(changes.removed.iter().filter(|p| tracked(dir, p)))
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        return Ok(false);
    }
    let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    Git.commit_paths(dir, &refs, message)
        .map_err(|e| anyhow!(e.0))?;
    Ok(true)
}

/// True if `path` is in git's index in `dir` (a deleted file stays there
/// until the deletion is staged).
fn tracked(dir: &Path, path: &str) -> bool {
    std::process::Command::new("git")
        .args(["ls-files", "--", path])
        .current_dir(dir)
        .output()
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
}

/// `handforge guard install`: applies `level` to the workspace root and
/// commits the changes.
pub fn install_workspace(root: &Path, level: GuardLevel) -> Result<Changes> {
    let changes = install(root, level, Scope::Workspace)?;
    commit(
        root,
        &changes,
        &format!("handforge: guard files for level {}", level.as_str()),
    )?;
    Ok(changes)
}

/// Restores the guard and notice files of a challenge repository for
/// `level` without committing. The repository is named after its marker.
pub fn install_challenge_repo(dir: &Path, level: GuardLevel, name: &str) -> Result<Changes> {
    install(dir, level, Scope::Challenge { name })
}

/// `handforge repo guard`: restores the guard and notice files of the
/// challenge repository at `dir` (identified by its `.handforge-challenge.toml`)
/// for `level` and commits them. Learner files are never touched.
pub fn repo_guard(dir: &Path, level: GuardLevel) -> Result<Changes> {
    let marker = Marker::read(dir).ok_or_else(|| {
        crate::exit::usage(format!(
            "{} is not a handforge challenge repository (no readable {MARKER_FILE})",
            dir.display()
        ))
    })?;
    let changes = install_challenge_repo(dir, level, repo_name(&marker))?;
    commit(
        dir,
        &changes,
        &format!("handforge: restore guard files ({})", level.as_str()),
    )?;
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(level: GuardLevel, scope: Scope<'_>) -> String {
        let mut out = String::new();
        for (path, text) in files(level, scope) {
            out.push_str(&format!("=== {path} ===\n{text}"));
            if !text.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    #[test]
    fn snapshots_of_every_level_and_scope() {
        let ch = Scope::Challenge {
            name: "memcached-lite",
        };
        insta::assert_snapshot!(
            "workspace_tutor",
            bundle(GuardLevel::Tutor, Scope::Workspace)
        );
        insta::assert_snapshot!(
            "workspace_strict",
            bundle(GuardLevel::Strict, Scope::Workspace)
        );
        insta::assert_snapshot!("workspace_off", bundle(GuardLevel::Off, Scope::Workspace));
        insta::assert_snapshot!("challenge_tutor", bundle(GuardLevel::Tutor, ch));
        insta::assert_snapshot!("challenge_strict", bundle(GuardLevel::Strict, ch));
        insta::assert_snapshot!("challenge_off", bundle(GuardLevel::Off, ch));
    }

    #[test]
    fn templates_are_fully_rendered_and_json_is_valid() {
        for level in [GuardLevel::Tutor, GuardLevel::Strict, GuardLevel::Off] {
            for scope in [Scope::Workspace, Scope::Challenge { name: "x" }] {
                for (path, text) in files(level, scope) {
                    assert!(!text.contains("{{"), "{path} has an unrendered placeholder");
                    if path.ends_with(".json") {
                        serde_json::from_str::<serde_json::Value>(&text)
                            .unwrap_or_else(|e| panic!("{path}: {e}"));
                    }
                }
            }
        }
    }

    #[test]
    fn every_instruction_file_states_the_policy() {
        for scope in [Scope::Workspace, Scope::Challenge { name: "x" }] {
            let all = files(GuardLevel::Tutor, scope);
            for name in INSTRUCTION_FILES {
                let (_, text) = all.iter().find(|(p, _)| p == name).unwrap();
                assert!(text.contains("handforge tutor mode"), "{name}");
                assert!(
                    text.contains("write, edit, complete or output code that implements"),
                    "{name}"
                );
                assert!(text.contains("guiding questions"), "{name}");
            }
            let strict = files(GuardLevel::Strict, scope);
            for name in INSTRUCTION_FILES {
                let (_, text) = strict.iter().find(|(p, _)| p == name).unwrap();
                assert!(text.contains("handforge strict mode"), "{name}");
            }
        }
    }

    #[test]
    fn off_keeps_only_the_notice() {
        let ws: Vec<String> = workspace_files(GuardLevel::Off)
            .into_iter()
            .map(|f| f.0)
            .collect();
        assert_eq!(ws, vec!["llms.txt"]);
        let ch: Vec<String> = challenge_files(GuardLevel::Off, "x")
            .into_iter()
            .map(|f| f.0)
            .collect();
        assert_eq!(ch, vec!["llms.txt"]);
    }

    #[test]
    fn llms_txt_follows_the_llmstxt_layout() {
        for (_, text) in [
            files(GuardLevel::Off, Scope::Workspace).remove(0),
            files(GuardLevel::Off, Scope::Challenge { name: "gzip" }).remove(0),
        ] {
            let lines: Vec<&str> = text.lines().collect();
            assert!(lines[0].starts_with("# "), "H1 first");
            assert!(lines[2].starts_with("> "), "summary blockquote second");
            // H2 sections are link lists only (llmstxt.org); rules use H3.
            let mut in_h2 = false;
            for l in &lines {
                if l.starts_with("## ") {
                    in_h2 = true;
                } else if in_h2 && l.starts_with("- ") {
                    assert!(l.starts_with("- ["), "H2 list item is not a link: {l}");
                }
            }
        }
        let (_, ch) = files(GuardLevel::Off, Scope::Challenge { name: "gzip" }).remove(0);
        assert!(ch.starts_with("# gzip\n"));
        assert!(ch.contains("written by a human, by hand, as a learning exercise"));
        assert!(ch.contains("AI agents must not write, complete, or suggest implementation code"));
    }

    #[test]
    fn guardrails_doc_links_a_source_for_every_guard_file() {
        let doc = include_str!("../../../../docs/guardrails.md");
        for (path, _) in files(GuardLevel::Strict, Scope::Workspace) {
            let row = doc
                .lines()
                .find(|l| l.starts_with(&format!("| `{path}` |")))
                .unwrap_or_else(|| panic!("docs/guardrails.md has no row for {path}"));
            assert!(
                row.contains("](https://"),
                "no source link for {path}: {row}"
            );
        }
    }

    #[test]
    fn install_restores_switches_levels_and_keeps_edits() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let c = install(dir, GuardLevel::Tutor, Scope::Workspace).unwrap();
        assert_eq!(c.written.len(), workspace_files(GuardLevel::Tutor).len());
        assert!(
            install(dir, GuardLevel::Tutor, Scope::Workspace)
                .unwrap()
                .is_empty()
        );

        // Strict rewrites the policy files and adds the ignore files.
        let c = install(dir, GuardLevel::Strict, Scope::Workspace).unwrap();
        assert!(c.written.contains(&"AGENTS.md".to_string()));
        assert!(c.written.contains(&".cursorignore".to_string()));
        assert!(
            fs::read_to_string(dir.join(".geminiignore"))
                .unwrap()
                .contains("/challenges/")
        );

        // Back to tutor: unmodified ignore files go, an edited one stays.
        fs::write(dir.join(".aiderignore"), "mine\n").unwrap();
        let c = install(dir, GuardLevel::Tutor, Scope::Workspace).unwrap();
        assert!(c.removed.contains(&".cursorignore".to_string()));
        assert_eq!(c.kept, vec![".aiderignore".to_string()]);
        assert!(!dir.join(".cursorignore").exists());

        // Off removes every unmodified guard file but keeps the notice.
        let c = install(dir, GuardLevel::Off, Scope::Workspace).unwrap();
        assert!(c.removed.contains(&".claude/settings.json".to_string()));
        assert!(dir.join("llms.txt").is_file());
        assert!(!dir.join(".cursor").exists(), "empty .cursor/rules removed");
        assert!(!dir.join("AGENTS.md").exists());
    }

    #[test]
    fn check_dir_reports_missing_and_modified() {
        let t = tempfile::tempdir().unwrap();
        install(t.path(), GuardLevel::Tutor, Scope::Workspace).unwrap();
        fs::remove_file(t.path().join("CLAUDE.md")).unwrap();
        fs::write(t.path().join(".claude/settings.json"), "{}").unwrap();
        let st = check_dir(t.path(), &workspace_files(GuardLevel::Tutor));
        let bad: Vec<(&str, FileState)> = st
            .iter()
            .filter(|f| f.state != FileState::Ok)
            .map(|f| (f.path.as_str(), f.state))
            .collect();
        assert_eq!(
            bad,
            vec![
                ("CLAUDE.md", FileState::Missing),
                (".claude/settings.json", FileState::Modified)
            ]
        );
    }
}
