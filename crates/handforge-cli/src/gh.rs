//! The learner's GitHub CLI (`gh`): handforge never stores GitHub tokens.
//! `$HANDFORGE_GH` replaces the program (tests use a fake).

use std::io::Write;
use std::process::{Command, Output, Stdio};

use handforge_core::ports::{IssueTracker, PortError};

/// `gh`, or `$HANDFORGE_GH`.
pub fn program() -> String {
    std::env::var("HANDFORGE_GH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "gh".to_string())
}

/// Runs `gh` with `args`; `None` if it cannot be started (not installed).
pub fn run(args: &[&str]) -> Option<Output> {
    Command::new(program())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()
}

/// Runs `gh` with `args`, writing `stdin` to it.
pub fn run_with_input(args: &[&str], stdin: &str) -> Option<Output> {
    let mut child = Command::new(program())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(stdin.as_bytes());
    }
    child.wait_with_output().ok()
}

/// Whether `gh` is installed and logged in.
pub enum Auth {
    Ok,
    NotLoggedIn,
    Missing,
}

pub fn auth() -> Auth {
    match run(&["auth", "status"]) {
        Some(o) if o.status.success() => Auth::Ok,
        Some(_) => Auth::NotLoggedIn,
        None => Auth::Missing,
    }
}

fn failure(what: &str, out: Option<Output>) -> PortError {
    match out {
        None => PortError(format!("{what}: the GitHub CLI `gh` is not installed")),
        Some(o) => PortError(format!(
            "{what}: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
    }
}

/// Ensures `label` exists in `repo` (`gh label create --force` creates or
/// updates it). Errors are ignored: without permission the issue is still
/// created, without the label.
pub fn ensure_label(repo: &str, label: &str, color: &str, description: &str) {
    let _ = run(&[
        "label",
        "create",
        label,
        "--repo",
        repo,
        "--force",
        "--color",
        color,
        "--description",
        description,
    ]);
}

/// The issue number at the end of an issue URL.
pub fn issue_number(url: &str) -> Option<u64> {
    url.trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()?
        .parse()
        .ok()
}

/// Release issues through `gh issue create/close`.
pub struct GhIssues;

impl IssueTracker for GhIssues {
    fn open(
        &self,
        repo: &str,
        title: &str,
        body: &str,
        labels: &[&str],
    ) -> Result<(u64, String), PortError> {
        let mut args = vec![
            "issue",
            "create",
            "--repo",
            repo,
            "--title",
            title,
            "--body-file",
            "-",
        ];
        for l in labels {
            args.extend(["--label", l]);
        }
        let out = run_with_input(&args, body);
        match out {
            Some(o) if o.status.success() => {
                let stdout = String::from_utf8_lossy(&o.stdout);
                let url = stdout
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("http"))
                    .unwrap_or_default()
                    .to_string();
                let number = issue_number(&url).ok_or_else(|| {
                    PortError(format!("`gh issue create` printed no issue URL: {stdout}"))
                })?;
                Ok((number, url))
            }
            other => Err(failure("`gh issue create` failed", other)),
        }
    }

    fn close(&self, repo: &str, number: u64, comment: &str) -> Result<(), PortError> {
        let n = number.to_string();
        let out = run(&["issue", "close", &n, "--repo", repo, "--comment", comment]);
        match out {
            Some(o) if o.status.success() => Ok(()),
            other => Err(failure("`gh issue close` failed", other)),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn issue_numbers() {
        assert_eq!(
            super::issue_number("https://github.com/a/b/issues/42\n"),
            Some(42)
        );
        assert_eq!(super::issue_number("nope"), None);
    }
}
