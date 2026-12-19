//! Solution repository URLs.
//!
//! handforge stores and checks the anonymous HTTPS URL of every solution
//! repository. SSH remotes are normalized to HTTPS, credentials are never
//! stored, and paths inside a repository are validated.

use std::fmt;

/// Why a repository URL or path was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlError(pub String);

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UrlError {}

/// A normalized repository URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoUrl {
    /// The anonymous URL handforge stores and fetches (`https://…`, or
    /// `http://…` for local test servers).
    pub url: String,
    /// True when the input was an SSH remote that was rewritten.
    pub from_ssh: bool,
    /// True when user info (a name or token) was removed from the URL.
    pub stripped_credentials: bool,
}

/// Normalizes a repository URL to its anonymous HTTPS form.
///
/// - `git@host:owner/repo.git` → `https://host/owner/repo.git`
/// - `ssh://git@host:22/owner/repo.git` → `https://host/owner/repo.git`
/// - `https://user:token@host/owner/repo` → `https://host/owner/repo`
///
/// Trailing slashes are removed; a `.git` suffix is kept as given. Local
/// paths, `file://` and `git://` URLs are rejected.
pub fn normalize(input: &str) -> Result<RepoUrl, UrlError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(UrlError("the repository URL is empty".into()));
    }
    let lower = raw.to_ascii_lowercase();
    let (scheme, rest, from_ssh): (&str, String, bool) = if let Some(rest) =
        strip_prefix_ci(raw, "https://")
    {
        ("https", rest.to_string(), false)
    } else if let Some(rest) = strip_prefix_ci(raw, "http://") {
        ("http", rest.to_string(), false)
    } else if let Some(rest) = strip_prefix_ci(raw, "ssh://") {
        ("https", ssh_url_rest(rest)?.to_string(), true)
    } else if lower.starts_with("git+ssh://") || lower.starts_with("ssh+git://") {
        let rest = &raw[raw.find("://").map_or(0, |i| i + 3)..];
        ("https", ssh_url_rest(rest)?.to_string(), true)
    } else if lower.starts_with("file://") || lower.starts_with("git://") {
        return Err(UrlError(format!(
            "`{raw}` is not an HTTPS or SSH URL; use the repository's public https:// URL"
        )));
    } else if let Some(rest) = scp_like(raw) {
        ("https", rest, true)
    } else {
        return Err(UrlError(format!(
            "`{raw}` is not a repository URL; use the public https:// URL, such as https://github.com/you/handforge-http-server"
        )));
    };
    // `rest` is `[userinfo@]host[:port]/path`.
    let rest = rest.as_str();
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (host_port, stripped) = match authority.rfind('@') {
        Some(i) => (&authority[i + 1..], true),
        None => (authority, false),
    };
    let host_port = if from_ssh {
        // An SSH port means nothing for HTTPS.
        host_port.split(':').next().unwrap_or(host_port)
    } else {
        host_port
    };
    if host_port.is_empty() || host_port.starts_with(':') {
        return Err(UrlError(format!("`{raw}` has no host")));
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = path.trim_end_matches('/');
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Err(UrlError(format!(
            "`{raw}` names a host but no repository; add the owner and name, such as https://{host_port}/you/repo"
        )));
    }
    if segments.iter().any(|s| *s == "." || *s == "..") {
        return Err(UrlError(format!("`{raw}` has `.` or `..` in its path")));
    }
    Ok(RepoUrl {
        url: format!(
            "{scheme}://{}/{}",
            host_port.to_ascii_lowercase(),
            segments.join("/")
        ),
        from_ssh,
        stripped_credentials: stripped && !from_ssh,
    })
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &s[prefix.len()..])
}

fn ssh_url_rest(rest: &str) -> Result<&str, UrlError> {
    if rest.is_empty() {
        return Err(UrlError("the SSH URL has no host".into()));
    }
    Ok(rest)
}

/// `[user@]host:path` (scp-like SSH syntax) → `host/path`.
fn scp_like(raw: &str) -> Option<String> {
    // `C:\…` and other paths with a backslash are local paths.
    if raw.contains('\\') || raw.starts_with('/') || raw.starts_with('.') {
        return None;
    }
    let colon = raw.find(':')?;
    let (left, right) = (&raw[..colon], &raw[colon + 1..]);
    if left.is_empty() || right.is_empty() || left.contains('/') || right.starts_with("//") {
        return None;
    }
    let host = left.rsplit('@').next().unwrap_or(left);
    if host.is_empty() {
        return None;
    }
    Some(format!("{host}/{}", right.trim_start_matches('/')))
}

/// Whether two repository URLs name the same repository once normalized:
/// a trailing `.git` or `/` makes no difference (`gh repo create` prints the
/// URL without `.git` but sets `origin` with it).
pub fn same_repo(a: &str, b: &str) -> bool {
    fn key(u: &str) -> Option<String> {
        let n = normalize(u).ok()?.url;
        let n = n.trim_end_matches('/');
        Some(n.strip_suffix(".git").unwrap_or(n).to_string())
    }
    matches!((key(a), key(b)), (Some(x), Some(y)) if x == y)
}

/// Validates the path of a challenge inside a repository (`--path`): a
/// relative path without `..`. `.` and the empty string mean the root, which
/// is returned as `None`.
pub fn normalize_path(path: &str) -> Result<Option<String>, UrlError> {
    let p = path.trim().trim_matches('/');
    if p.is_empty() || p == "." {
        return Ok(None);
    }
    if path.trim().starts_with('/') || p.contains('\\') {
        return Err(UrlError(format!(
            "--path `{path}` must be relative to the repository root"
        )));
    }
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if parts.contains(&"..") {
        return Err(UrlError(format!("--path `{path}` must not contain `..`")));
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Ok(Some(parts.join("/")))
}

/// The repository name `handforge repo create` uses: the prefix plus the arc
/// id (for arc parts) or the challenge id.
pub fn repo_name(prefix: &str, challenge: &str, arc: Option<&str>) -> String {
    format!("{prefix}{}", arc.unwrap_or(challenge))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> String {
        normalize(s).unwrap().url
    }

    #[test]
    fn ssh_remote_is_normalized() {
        // Scenario: SSH remote normalized.
        let r = normalize("git@github.com:alice/my-jq.git").unwrap();
        assert_eq!(r.url, "https://github.com/alice/my-jq.git");
        assert!(r.from_ssh);
        assert_eq!(
            url("ssh://git@github.com:22/alice/my-jq.git"),
            "https://github.com/alice/my-jq.git"
        );
        assert_eq!(
            url("ssh://git@gitlab.com/group/sub/repo"),
            "https://gitlab.com/group/sub/repo"
        );
        assert_eq!(
            url("git+ssh://git@codeberg.org/alice/kv.git"),
            "https://codeberg.org/alice/kv.git"
        );
        assert_eq!(url("github.com:alice/x"), "https://github.com/alice/x");
    }

    #[test]
    fn https_is_kept_and_cleaned() {
        assert_eq!(
            url("https://github.com/alice/my-jq"),
            "https://github.com/alice/my-jq"
        );
        assert_eq!(
            url("  HTTPS://GitHub.com/alice/my-jq/  "),
            "https://github.com/alice/my-jq"
        );
        assert_eq!(
            url("http://127.0.0.1:8080/alice/kv.git"),
            "http://127.0.0.1:8080/alice/kv.git"
        );
        let r = normalize("https://alice:ghp_secret@github.com/alice/x.git").unwrap();
        assert_eq!(r.url, "https://github.com/alice/x.git");
        assert!(r.stripped_credentials);
        assert_eq!(
            url("https://github.com/a/b?tab=readme#x"),
            "https://github.com/a/b"
        );
    }

    #[test]
    fn same_repo_ignores_the_git_suffix() {
        assert!(same_repo(
            "git@github.com:alice/kv.git",
            "https://github.com/alice/kv"
        ));
        assert!(same_repo(
            "https://GitHub.com/alice/kv/",
            "https://github.com/alice/kv.git"
        ));
        assert!(!same_repo(
            "https://github.com/alice/kv",
            "https://github.com/alice/kv2"
        ));
        assert!(!same_repo("not a url", "not a url"));
    }

    #[test]
    fn local_and_unsupported_urls_are_rejected() {
        for bad in [
            "",
            "/home/alice/repo",
            "./repo",
            "file:///tmp/repo",
            "git://github.com/a/b",
            "https://github.com",
            "https://github.com/",
            "C:\\repo",
            "not a url",
            "https://github.com/a/../b",
        ] {
            assert!(normalize(bad).is_err(), "{bad} accepted");
        }
    }

    #[test]
    fn paths_inside_a_repository() {
        assert_eq!(normalize_path(".").unwrap(), None);
        assert_eq!(normalize_path("").unwrap(), None);
        assert_eq!(normalize_path("./").unwrap(), None);
        assert_eq!(
            normalize_path("challenges/jq-lite/").unwrap().as_deref(),
            Some("challenges/jq-lite")
        );
        assert_eq!(normalize_path("./a//b").unwrap().as_deref(), Some("a/b"));
        assert!(normalize_path("/abs").is_err());
        assert!(normalize_path("a/../b").is_err());
    }

    #[test]
    fn repository_names() {
        assert_eq!(
            repo_name("handforge-", "jq-lite", None),
            "handforge-jq-lite"
        );
        assert_eq!(
            repo_name("handforge-", "redis-protocol", Some("redis")),
            "handforge-redis"
        );
    }
}
