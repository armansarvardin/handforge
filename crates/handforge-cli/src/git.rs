//! The git adapter: shells out to the `git` CLI.

use std::path::Path;
use std::process::Command;

use handforge_core::ports::{PortError, Vcs};

#[derive(Debug, Clone, Copy, Default)]
pub struct Git;

impl Git {
    fn run(dir: &Path, args: &[&str]) -> Result<String, PortError> {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .map_err(|e| PortError(format!("cannot run git: {e}; install git and try again")))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(PortError(format!(
                "`git {}` failed in {}: {}",
                args.join(" "),
                dir.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }

    /// Checks that git is installed and has a commit identity, so commands can
    /// fail before writing anything.
    pub fn preflight(dir: &Path) -> Result<(), PortError> {
        Self::run(dir, &["--version"])?;
        Self::run(dir, &["var", "GIT_COMMITTER_IDENT"]).map_err(|_| {
            PortError(
                "git has no commit identity; run `git config --global user.name \"Your Name\"` and `git config --global user.email you@example.com`".into(),
            )
        })?;
        Ok(())
    }

    pub fn is_repo(dir: &Path) -> bool {
        dir.join(".git").exists()
    }

    /// True if there is nothing staged to commit.
    fn nothing_staged(dir: &Path) -> bool {
        Command::new("git")
            .args(["diff", "--cached", "--quiet"])
            .current_dir(dir)
            .status()
            .is_ok_and(|s| s.success())
    }

    fn has_head(dir: &Path) -> bool {
        Self::run(dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
    }

    fn commit(dir: &Path, message: &str) -> Result<(), PortError> {
        if Self::has_head(dir) && Self::nothing_staged(dir) {
            return Ok(());
        }
        Self::run(dir, &["commit", "-q", "--no-verify", "-m", message]).map(drop)
    }

    /// The URL of a remote, if it exists.
    pub fn remote_url(dir: &Path, name: &str) -> Option<String> {
        Self::run(dir, &["remote", "get-url", name])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn add_remote(dir: &Path, name: &str, url: &str) -> Result<(), PortError> {
        Self::run(dir, &["remote", "add", name, url]).map(drop)
    }

    /// Resolves a ref to a full commit SHA.
    pub fn resolve_commit(dir: &Path, rev: &str) -> Option<String> {
        Self::run(
            dir,
            &["rev-parse", "--verify", "-q", &format!("{rev}^{{commit}}")],
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 40)
    }

    /// True if `rev` names a tag.
    pub fn is_tag(dir: &Path, rev: &str) -> bool {
        Self::run(
            dir,
            &["rev-parse", "--verify", "-q", &format!("refs/tags/{rev}")],
        )
        .is_ok()
    }

    /// `git status --porcelain` output (empty when the tree is clean).
    pub fn porcelain(dir: &Path) -> String {
        Self::run(dir, &["status", "--porcelain"]).unwrap_or_default()
    }

    /// Commits reachable from `sha` but from no remote-tracking ref.
    pub fn count_unpushed(dir: &Path, sha: &str) -> u32 {
        Self::run(dir, &["rev-list", "--count", sha, "--not", "--remotes"])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Runs `git push <args>` with the learner's own git setup, showing
    /// git's output.
    pub fn push(dir: &Path, args: &[&str]) -> Result<(), PortError> {
        let status = Command::new("git")
            .arg("push")
            .args(args)
            .current_dir(dir)
            .status()
            .map_err(|e| PortError(format!("cannot run git: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(PortError(format!("`git push {}` failed", args.join(" "))))
        }
    }

    /// The commit subjects on HEAD, newest first.
    pub fn log_subjects(dir: &Path) -> Result<Vec<String>, PortError> {
        Ok(Self::run(dir, &["log", "--format=%s"])?
            .lines()
            .map(str::to_owned)
            .collect())
    }
}

impl Vcs for Git {
    fn init_repo(&self, dir: &Path) -> Result<(), PortError> {
        Self::run(dir, &["init", "-q"]).map(drop)
    }

    fn commit_all(&self, dir: &Path, message: &str) -> Result<(), PortError> {
        Self::run(dir, &["add", "-A"])?;
        Self::commit(dir, message)
    }

    fn commit_paths(&self, dir: &Path, paths: &[&Path], message: &str) -> Result<(), PortError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut add = vec!["add", "--"];
        let owned: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        add.extend(owned.iter().map(String::as_str));
        Self::run(dir, &add)?;
        let mut commit = vec!["commit", "-q", "--no-verify", "-m", message, "--"];
        commit.extend(owned.iter().map(String::as_str));
        if Self::has_head(dir) && Self::nothing_staged(dir) {
            return Ok(());
        }
        Self::run(dir, &commit).map(drop)
    }
}

/// The auto-commit message for a milestone's first local pass.
pub fn auto_commit_message(challenge: &str, milestone: &str) -> String {
    format!("handforge: {challenge} {milestone} passed")
}

/// Commits the learner's work when a milestone passes locally for the first
/// time and `git.auto_commit = true`. Never pushes. Returns whether it committed.
pub fn auto_commit(dir: &Path, challenge: &str, milestone: &str) -> Result<bool, PortError> {
    if !Git::is_repo(dir) {
        return Ok(false);
    }
    let before = Git::run(dir, &["rev-parse", "-q", "--verify", "HEAD"]).ok();
    Git.commit_all(dir, &auto_commit_message(challenge, milestone))?;
    let after = Git::run(dir, &["rev-parse", "-q", "--verify", "HEAD"]).ok();
    Ok(before != after)
}
