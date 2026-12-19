//! Public solution repositories: the anonymous access check, the cached
//! evaluation mirror and the extraction of a commit's tracked files.
//!
//! Every git command here runs with a credential-free environment: an empty
//! `HOME` and `XDG_CONFIG_HOME`, no system or global git config, no terminal
//! prompts, an askpass that always fails and an empty credential helper. So
//! a repository counts as public only if anyone could fetch it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::exit::refused;

/// Environment variables passed through to anonymous git: proxies and
/// certificate stores, which some networks need, but nothing that can carry
/// credentials or configuration.
const PASS_THROUGH: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "http_proxy",
    "https_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "no_proxy",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "GIT_SSL_CAINFO",
];

/// Why a repository could not be fetched anonymously.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessError {
    /// Authentication was required, or the repository does not exist.
    NotPublic { url: String, detail: String },
    /// The host could not be reached (offline, DNS, refused connection).
    Unreachable { url: String, detail: String },
}

impl AccessError {
    /// The refusal shown to the learner.
    pub fn to_error(&self) -> anyhow::Error {
        match self {
            AccessError::NotPublic { url, detail } => refused(format!(
                "{url} cannot be fetched anonymously. Challenge repositories must be public: anyone must be able to clone them over HTTPS without credentials. Make the repository public (or fix the URL) and try again. (git said: {detail})"
            )),
            AccessError::Unreachable { url, detail } => refused(format!(
                "cannot reach {url}: {detail}. This needs the network; check your connection and try again"
            )),
        }
    }
}

/// A git command with the credential-free environment.
pub struct Anonymous {
    home: tempfile::TempDir,
}

impl Anonymous {
    pub fn new() -> Result<Anonymous> {
        Ok(Anonymous {
            home: tempfile::Builder::new()
                .prefix("handforge-anon-")
                .tempdir()
                .context("cannot create a temporary directory")?,
        })
    }

    pub fn git(&self) -> Command {
        let mut c = Command::new("git");
        c.env_clear();
        for var in PASS_THROUGH {
            if let Some(v) = std::env::var_os(var) {
                c.env(var, v);
            }
        }
        c.env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.path().join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "false")
            .env("SSH_ASKPASS", "false")
            .env("GCM_INTERACTIVE", "never")
            .args([
                "-c",
                "credential.helper=",
                "-c",
                "core.askPass=false",
                "-c",
                "http.lowSpeedLimit=1",
                "-c",
                "http.lowSpeedTime=60",
                "-c",
                "protocol.file.allow=never",
            ])
            .stdin(Stdio::null());
        c
    }
}

/// Classifies git's stderr after a failed anonymous fetch.
fn classify(url: &str, stderr: &str) -> AccessError {
    let detail = stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("git failed")
        .trim_start_matches("fatal: ")
        .to_string();
    let lower = stderr.to_ascii_lowercase();
    let network = [
        "could not resolve host",
        "failed to connect",
        "couldn't connect",
        "connection refused",
        "network is unreachable",
        "connection timed out",
        "operation timed out",
        "no route to host",
        "temporary failure in name resolution",
    ];
    if network.iter().any(|n| lower.contains(n)) {
        AccessError::Unreachable {
            url: url.to_string(),
            detail,
        }
    } else {
        AccessError::NotPublic {
            url: url.to_string(),
            detail,
        }
    }
}

/// `git ls-remote` without credentials: the remote's branches and tags as
/// `(sha, ref)`. Success means the repository is public.
pub fn ls_remote(url: &str) -> Result<Vec<(String, String)>, AccessError> {
    let anon = Anonymous::new().map_err(|e| AccessError::Unreachable {
        url: url.to_string(),
        detail: e.to_string(),
    })?;
    let out = anon
        .git()
        .args(["ls-remote", "--heads", "--tags", url])
        .output()
        .map_err(|e| AccessError::Unreachable {
            url: url.to_string(),
            detail: format!("cannot run git: {e}"),
        })?;
    if !out.status.success() {
        return Err(classify(url, &String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (sha, r) = l.split_once('\t')?;
            Some((sha.to_string(), r.to_string()))
        })
        .collect())
}

/// The cache directory for evaluation mirrors.
fn cache_dir() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => crate::workspace::home()?.join(".cache"),
    };
    Ok(base.join("handforge/repos"))
}

/// A bare mirror of a public repository with every branch and tag, fetched
/// without blobs (they are fetched on demand when a commit is extracted).
pub struct Mirror {
    pub dir: PathBuf,
    pub url: String,
    anon: Anonymous,
}

impl Mirror {
    /// Creates or updates `~/.cache/handforge/repos/<sha256(url)>.git`.
    pub fn fetch(url: &str) -> Result<Mirror> {
        let hash = hex(&Sha256::digest(url.as_bytes()));
        let dir = cache_dir()?.join(format!("{}.git", &hash[..32]));
        let anon = Anonymous::new()?;
        if !dir.join("HEAD").is_file() {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
            run(anon.git().arg("init").arg("--bare").arg("-q").arg(&dir))?;
            run(anon
                .git()
                .arg("-C")
                .arg(&dir)
                .args(["remote", "add", "origin", url]))?;
        }
        run(anon
            .git()
            .arg("-C")
            .arg(&dir)
            .args(["remote", "set-url", "origin", url]))?;
        let out = anon
            .git()
            .arg("-C")
            .arg(&dir)
            .args([
                "fetch",
                "-q",
                "--prune",
                "--prune-tags",
                "--force",
                "--filter=blob:none",
                "origin",
                "+refs/heads/*:refs/heads/*",
                "+refs/tags/*:refs/tags/*",
            ])
            .output()
            .context("cannot run git")?;
        if !out.status.success() {
            return Err(classify(url, &String::from_utf8_lossy(&out.stderr)).to_error());
        }
        Ok(Mirror {
            dir,
            url: url.to_string(),
            anon,
        })
    }

    /// True if `sha` is a commit reachable from a fetched branch or tag.
    pub fn reachable(&self, sha: &str) -> bool {
        let exists = self
            .anon
            .git()
            .arg("-C")
            .arg(&self.dir)
            .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !exists {
            return false;
        }
        self.anon
            .git()
            .arg("-C")
            .arg(&self.dir)
            .args([
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                "--contains",
                sha,
            ])
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
    }

    /// Extracts the tracked files of `sha` (no `.git`) into `dest`.
    pub fn extract(&self, sha: &str, dest: &Path) -> Result<()> {
        let mut child = self
            .anon
            .git()
            .arg("-C")
            .arg(&self.dir)
            .args(["archive", "--format=tar", sha])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("cannot run git archive")?;
        let stdout = child.stdout.take().expect("piped");
        let unpacked = tar::Archive::new(stdout).unpack(dest);
        let out = child.wait_with_output()?;
        if !out.status.success() {
            return Err(refused(format!(
                "cannot extract {sha} from {}: {}",
                self.url,
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        unpacked.with_context(|| format!("cannot unpack {sha} into {}", dest.display()))?;
        Ok(())
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let out = cmd.output().context("cannot run git")?;
    if out.status.success() {
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "git failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_failures_are_not_public_and_dns_failures_unreachable() {
        let e = classify(
            "https://github.com/a/b",
            "remote: Repository not found.\nfatal: repository 'https://github.com/a/b/' not found\n",
        );
        assert!(matches!(e, AccessError::NotPublic { .. }));
        let e = classify(
            "https://x.invalid/a/b",
            "fatal: unable to access 'https://x.invalid/a/b/': Could not resolve host: x.invalid\n",
        );
        assert!(matches!(e, AccessError::Unreachable { .. }));
        let e = classify(
            "http://127.0.0.1:1/a.git",
            "fatal: could not read Username for 'http://127.0.0.1:1': terminal prompts disabled\n",
        );
        assert!(matches!(e, AccessError::NotPublic { .. }));
    }

    #[test]
    fn must_be_public_message() {
        let e = AccessError::NotPublic {
            url: "https://github.com/a/b".into(),
            detail: "not found".into(),
        }
        .to_error();
        assert!(e.to_string().contains("must be public"));
    }
}
