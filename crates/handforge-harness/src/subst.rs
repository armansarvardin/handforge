//! Placeholder substitution: `{port}`, `{fixtures}`, `{tmp}`, `{upstream.<name>}`.
//!
//! Only the placeholders listed here are replaced. Any other text in braces,
//! such as JSON or a regex quantifier, is left alone.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;

/// The values available to one case.
#[derive(Debug, Clone, Default)]
pub(crate) struct Subst {
    /// The server's port (server cases only).
    pub port: Option<u16>,
    /// Absolute path of the challenge's `fixtures/` directory.
    pub fixtures: PathBuf,
    /// Absolute path of the case's temporary directory.
    pub tmp: Option<PathBuf>,
    /// Addresses of the fixture upstream services started for the case.
    pub upstreams: BTreeMap<String, SocketAddr>,
    /// Probe-specific extras such as `{client}`.
    pub extra: BTreeMap<String, String>,
}

impl Subst {
    /// Replaces every known placeholder in `text`.
    pub(crate) fn apply(&self, text: &str) -> String {
        replace_placeholders(text, |key| self.lookup(key))
    }

    /// A copy with an extra placeholder (used for `{client}` in probes).
    pub(crate) fn with_extra(&self, key: &str, value: impl Into<String>) -> Subst {
        let mut s = self.clone();
        s.extra.insert(key.to_string(), value.into());
        s
    }

    fn lookup(&self, key: &str) -> Option<String> {
        match key {
            "port" => self.port.map(|p| p.to_string()),
            "fixtures" => Some(self.fixtures.display().to_string()),
            "tmp" => self.tmp.as_ref().map(|t| t.display().to_string()),
            _ => {
                if let Some(rest) = key.strip_prefix("upstream.") {
                    let (name, field) = split_upstream(rest);
                    let addr = self.upstreams.get(name)?;
                    return Some(match field {
                        None => addr.to_string(),
                        Some("port") => addr.port().to_string(),
                        Some("host") => addr.ip().to_string(),
                        Some("url") => format!("http://{addr}"),
                        Some(_) => return None,
                    });
                }
                self.extra.get(key).cloned()
            }
        }
    }
}

/// Splits `name.field` (field is one of `port`, `host`, `url`).
fn split_upstream(rest: &str) -> (&str, Option<&str>) {
    for field in ["port", "host", "url"] {
        if let Some(name) = rest.strip_suffix(field).and_then(|n| n.strip_suffix('.')) {
            return (name, Some(field));
        }
    }
    (rest, None)
}

/// Calls `lookup` for every `{key}` (no whitespace or braces inside) and
/// replaces it when `lookup` returns a value.
fn replace_placeholders(text: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find(['}', '{']) {
            Some(close) if after.as_bytes()[close] == b'}' => {
                let key = &after[..close];
                let plausible = !key.is_empty() && !key.contains(char::is_whitespace);
                match plausible.then(|| lookup(key)).flatten() {
                    Some(value) => out.push_str(&value),
                    None => {
                        out.push('{');
                        out.push_str(key);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where a string is used, which decides the placeholders it may contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// A CLI case: no `{port}`.
    Cli,
    /// A server case: `{port}` is available.
    Server,
}

/// Checks that every placeholder-looking `{…}` that names a harness
/// placeholder is valid in `scope` and refers to a declared upstream.
pub(crate) fn validate(
    text: &str,
    scope: Scope,
    upstreams: &BTreeSet<String>,
) -> Result<(), String> {
    let mut problem = None;
    replace_placeholders(text, |key| {
        if problem.is_some() {
            return None;
        }
        if key == "port" && scope == Scope::Cli {
            problem = Some(
                "`{port}` is only available in server cases (cases with `steps` or a `probe`)"
                    .to_string(),
            );
        } else if let Some(rest) = key.strip_prefix("upstream.") {
            let (name, _) = split_upstream(rest);
            if !upstreams.contains(name) {
                problem = Some(format!(
                    "`{{{key}}}` refers to upstream {name:?}, which this file does not declare"
                ));
            }
        }
        None
    });
    match problem {
        Some(p) => Err(p),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subst() -> Subst {
        Subst {
            port: Some(4000),
            fixtures: PathBuf::from("/c/fixtures"),
            tmp: Some(PathBuf::from("/tmp/x")),
            upstreams: BTreeMap::from([("api".to_string(), "127.0.0.1:5000".parse().unwrap())]),
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn replaces_known_placeholders_only() {
        let s = subst();
        assert_eq!(
            s.apply("--port {port} --root {fixtures}/www --cwd {tmp}"),
            "--port 4000 --root /c/fixtures/www --cwd /tmp/x"
        );
        assert_eq!(
            s.apply("{upstream.api} {upstream.api.port} {upstream.api.url} {upstream.api.host}"),
            "127.0.0.1:5000 5000 http://127.0.0.1:5000 127.0.0.1"
        );
        assert_eq!(s.apply(r#"{"a":{"b":1}}"#), r#"{"a":{"b":1}}"#);
        assert_eq!(
            s.apply("a{2,3} {unknown} { port } {"),
            "a{2,3} {unknown} { port } {"
        );
        assert_eq!(s.with_extra("client", "7").apply("k{client}"), "k7");
    }

    #[test]
    fn validation() {
        let ups = BTreeSet::from(["api".to_string()]);
        assert!(validate("{port}", Scope::Server, &ups).is_ok());
        assert!(
            validate("{port}", Scope::Cli, &ups)
                .unwrap_err()
                .contains("server cases")
        );
        assert!(validate("{upstream.api.url}", Scope::Cli, &ups).is_ok());
        assert!(
            validate("{upstream.db}", Scope::Server, &ups)
                .unwrap_err()
                .contains("does not declare")
        );
        assert!(validate(r#"{"json": true}"#, Scope::Cli, &ups).is_ok());
    }
}
