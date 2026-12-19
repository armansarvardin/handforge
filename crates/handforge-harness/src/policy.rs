//! Dependency policy enforcement.
//!
//! - **Rust**: `cargo metadata --format-version 1 --no-deps` lists the
//!   workspace members of the solution and their direct dependencies. Normal
//!   and build dependencies are checked; dev-dependencies are ignored because
//!   they cannot end up in the program. Path dependencies inside the solution
//!   that are not workspace members have their `Cargo.toml` read directly.
//! - **TypeScript/JavaScript**: `package.json` `dependencies`,
//!   `devDependencies` and `optionalDependencies` (and those of simple npm
//!   `workspaces`).
//!
//! Path dependencies that resolve inside the solution itself, or inside the
//! workspace's `challenges/` root (the learner's earlier challenges), are
//! always allowed. Any other path dependency is a violation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use handforge_core::model::{DependencyPolicy, PolicyKind};
use serde::Serialize;
use serde_json::Value;

/// Where a dependency comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DepSource {
    Registry,
    Git,
    Path,
}

/// One dependency that breaks the policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyViolation {
    /// The learner's package that declares it.
    pub package: String,
    /// The dependency's package name.
    pub dependency: String,
    pub source: DepSource,
    /// What is wrong, e.g. "this challenge allows only the standard library".
    pub message: String,
    /// The challenge's reason for the restriction.
    pub reason: String,
}

/// The result of a policy check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PolicyReport {
    /// `false` when the language declares no policy.
    pub checked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecosystem: Option<String>,
    pub violations: Vec<PolicyViolation>,
    /// The dependencies could not be read (the run then reports a violation
    /// unless the build fails first).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PolicyReport {
    pub fn ok(&self) -> bool {
        self.violations.is_empty() && self.error.is_none()
    }
}

/// A direct dependency as declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DirectDep {
    pub package: String,
    pub name: String,
    pub source: DepSource,
    /// Absolute path of a path dependency.
    pub path: Option<PathBuf>,
}

/// Checks the solution in `source_dir` against `policy`.
///
/// `language` selects the ecosystem (`rust` → Cargo; `typescript`,
/// `javascript`, `ts`, `js`, `node` → npm); other names are detected from
/// `Cargo.toml` or `package.json`. `challenges_root` is the workspace's
/// `challenges/` directory, whose projects may always be path dependencies.
pub fn check_dependency_policy(
    source_dir: &Path,
    language: &str,
    policy: &DependencyPolicy,
    challenges_root: Option<&Path>,
) -> PolicyReport {
    let ecosystem = match language {
        "rust" => Some("cargo"),
        "typescript" | "javascript" | "ts" | "js" | "node" => Some("npm"),
        _ if source_dir.join("Cargo.toml").exists() => Some("cargo"),
        _ if source_dir.join("package.json").exists() => Some("npm"),
        _ => None,
    };
    let mut report = PolicyReport {
        checked: true,
        ecosystem: ecosystem.map(String::from),
        ..PolicyReport::default()
    };
    let deps = match ecosystem {
        Some("cargo") => cargo_deps(source_dir),
        Some(_) => npm_deps(source_dir),
        None => Err(format!(
            "cannot tell how to read the dependencies of a {language} project"
        )),
    };
    match deps {
        Ok(deps) => report.violations = evaluate(&deps, policy, source_dir, challenges_root),
        Err(e) => report.error = Some(e),
    }
    report
}

/// Applies the policy to a list of direct dependencies.
pub(crate) fn evaluate(
    deps: &[DirectDep],
    policy: &DependencyPolicy,
    source_dir: &Path,
    challenges_root: Option<&Path>,
) -> Vec<PolicyViolation> {
    let canon = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
    };
    let src = canon(source_dir);
    let root = challenges_root.map(canon);
    let mut out = BTreeMap::new();
    for d in deps {
        let message = match d.source {
            DepSource::Path => {
                let p = d.path.as_deref().map(canon);
                let inside = |base: &Path| p.as_deref().is_some_and(|p| p.starts_with(base));
                if inside(&src) || root.as_deref().is_some_and(inside) {
                    continue;
                }
                let at = d
                    .path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                format!(
                    "path dependency at {at} is outside this project{}",
                    if root.is_some() {
                        " and outside your workspace's challenges/ directory"
                    } else {
                        ""
                    }
                )
            }
            DepSource::Registry | DepSource::Git => match policy.policy {
                PolicyKind::StdOnly => {
                    "this challenge allows only the standard library".to_string()
                }
                PolicyKind::Allowlist if policy.allow.iter().any(|a| a == &d.name) => continue,
                PolicyKind::Allowlist if policy.allow.is_empty() => {
                    format!("{} is not allowed (the allowlist is empty)", d.name)
                }
                PolicyKind::Allowlist => format!(
                    "{} is not on this challenge's allowlist ({})",
                    d.name,
                    policy.allow.join(", ")
                ),
            },
        };
        out.insert(
            (d.package.clone(), d.name.clone()),
            PolicyViolation {
                package: d.package.clone(),
                dependency: d.name.clone(),
                source: d.source,
                message,
                reason: policy.reason.clone(),
            },
        );
    }
    out.into_values().collect()
}

/// Direct normal and build dependencies of every workspace member.
fn cargo_deps(source_dir: &Path) -> Result<Vec<DirectDep>, String> {
    let manifest = source_dir.join("Cargo.toml");
    if !manifest.exists() {
        return Err(format!("{} does not exist", manifest.display()));
    }
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(&manifest)
        .env("CARGO_NET_OFFLINE", "true")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run cargo metadata: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo metadata failed: {}", err.trim()));
    }
    let meta: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("cannot parse cargo metadata output: {e}"))?;
    let members: BTreeSet<&str> = meta["workspace_members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut member_dirs = BTreeSet::new();
    let mut deps = Vec::new();
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        if !members.contains(pkg["id"].as_str().unwrap_or("")) {
            continue;
        }
        if let Some(dir) = pkg["manifest_path"]
            .as_str()
            .and_then(|m| Path::new(m).parent())
        {
            member_dirs.insert(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()));
        }
        let package = pkg["name"].as_str().unwrap_or("?").to_string();
        for d in pkg["dependencies"].as_array().into_iter().flatten() {
            if d["kind"].as_str() == Some("dev") {
                continue;
            }
            let name = d["name"].as_str().unwrap_or("?").to_string();
            let source = d["source"].as_str().unwrap_or("");
            let path = d["path"].as_str().map(PathBuf::from);
            let source = if path.is_some() {
                DepSource::Path
            } else if source.starts_with("git+") {
                DepSource::Git
            } else {
                DepSource::Registry
            };
            deps.push(DirectDep {
                package: package.clone(),
                name,
                source,
                path,
            });
        }
    }
    // Path crates inside the solution that are not workspace members: read
    // their manifests so their dependencies are checked too.
    let src = std::fs::canonicalize(source_dir).unwrap_or_else(|_| source_dir.to_path_buf());
    let mut seen = member_dirs.clone();
    let mut queue: Vec<PathBuf> = deps.iter().filter_map(|d| d.path.clone()).collect();
    while let Some(dir) = queue.pop() {
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        if !dir.starts_with(&src) || !seen.insert(dir.clone()) {
            continue;
        }
        for d in manifest_deps(&dir.join("Cargo.toml"))? {
            if let Some(p) = &d.path {
                queue.push(p.clone());
            }
            deps.push(d);
        }
    }
    Ok(deps)
}

/// Reads `[dependencies]`, `[build-dependencies]` and their `[target.*]`
/// forms from a `Cargo.toml` (used for non-member path crates).
fn manifest_deps(manifest: &Path) -> Result<Vec<DirectDep>, String> {
    let text = std::fs::read_to_string(manifest)
        .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    let doc: toml::Table = toml::from_str(&text)
        .map_err(|e| format!("cannot parse {}: {}", manifest.display(), e.message()))?;
    let dir = manifest.parent().unwrap_or(Path::new("."));
    let package = doc
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("?")
        .to_string();
    let mut tables: Vec<&toml::Table> = Vec::new();
    for key in ["dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(key).and_then(|v| v.as_table()) {
            tables.push(t);
        }
    }
    if let Some(targets) = doc.get("target").and_then(|v| v.as_table()) {
        for t in targets.values() {
            for key in ["dependencies", "build-dependencies"] {
                if let Some(t) = t.get(key).and_then(|v| v.as_table()) {
                    tables.push(t);
                }
            }
        }
    }
    let mut out = Vec::new();
    for t in tables {
        for (alias, spec) in t {
            let (name, source, path) = match spec {
                toml::Value::Table(s) => {
                    let name = s
                        .get("package")
                        .and_then(|v| v.as_str())
                        .unwrap_or(alias)
                        .to_string();
                    if let Some(p) = s.get("path").and_then(|v| v.as_str()) {
                        (name, DepSource::Path, Some(dir.join(p)))
                    } else if s.contains_key("git") {
                        (name, DepSource::Git, None)
                    } else {
                        (name, DepSource::Registry, None)
                    }
                }
                _ => (alias.clone(), DepSource::Registry, None),
            };
            out.push(DirectDep {
                package: package.clone(),
                name,
                source,
                path,
            });
        }
    }
    Ok(out)
}

/// Dependencies from `package.json` (and simple npm workspaces).
fn npm_deps(source_dir: &Path) -> Result<Vec<DirectDep>, String> {
    let read = |dir: &Path| -> Result<Value, String> {
        let p = dir.join("package.json");
        let text =
            std::fs::read_to_string(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("cannot parse {}: {e}", p.display()))
    };
    let root = read(source_dir)?;
    let mut dirs = vec![(source_dir.to_path_buf(), root.clone())];
    let patterns: Vec<String> = match &root["workspaces"] {
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        Value::Object(o) => o
            .get("packages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    };
    for pat in patterns {
        let candidates: Vec<PathBuf> = match pat.strip_suffix("/*") {
            Some(parent) => std::fs::read_dir(source_dir.join(parent))
                .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
                .unwrap_or_default(),
            None => vec![source_dir.join(&pat)],
        };
        for c in candidates {
            if c.join("package.json").exists() {
                let v = read(&c)?;
                dirs.push((c, v));
            }
        }
    }
    let members: BTreeSet<String> = dirs
        .iter()
        .filter_map(|(_, v)| v["name"].as_str().map(String::from))
        .collect();
    let mut out = Vec::new();
    for (dir, pkg) in &dirs {
        let package = pkg["name"].as_str().unwrap_or("package.json").to_string();
        for section in ["dependencies", "devDependencies", "optionalDependencies"] {
            for (name, spec) in pkg[section].as_object().into_iter().flatten() {
                let spec = spec.as_str().unwrap_or("");
                let (real, source, path) = if let Some(p) = ["file:", "link:", "portal:"]
                    .iter()
                    .find_map(|pre| spec.strip_prefix(pre))
                {
                    (name.clone(), DepSource::Path, Some(dir.join(p)))
                } else if spec.starts_with("workspace:") || members.contains(name) {
                    (name.clone(), DepSource::Path, Some(dir.clone()))
                } else if let Some(alias) = spec.strip_prefix("npm:") {
                    let real = match alias.rfind('@') {
                        Some(i) if i > 0 => &alias[..i],
                        _ => alias,
                    };
                    (real.to_string(), DepSource::Registry, None)
                } else if spec.starts_with("git")
                    || spec.contains("://")
                    || spec.starts_with("github:")
                {
                    (name.clone(), DepSource::Git, None)
                } else {
                    (name.clone(), DepSource::Registry, None)
                };
                out.push(DirectDep {
                    package: package.clone(),
                    name: real,
                    source,
                    path,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(kind: PolicyKind, allow: &[&str]) -> DependencyPolicy {
        DependencyPolicy {
            policy: kind,
            allow: allow.iter().map(|s| s.to_string()).collect(),
            reason: "Write it yourself.".into(),
        }
    }

    #[test]
    fn std_only_and_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let deps = vec![
            DirectDep {
                package: "app".into(),
                name: "serde_json".into(),
                source: DepSource::Registry,
                path: None,
            },
            DirectDep {
                package: "app".into(),
                name: "anyhow".into(),
                source: DepSource::Registry,
                path: None,
            },
        ];
        let v = evaluate(&deps, &policy(PolicyKind::StdOnly, &[]), dir.path(), None);
        assert_eq!(v.len(), 2);
        assert!(v[1].message.contains("only the standard library"));
        let v = evaluate(
            &deps,
            &policy(PolicyKind::Allowlist, &["anyhow"]),
            dir.path(),
            None,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].dependency, "serde_json");
        assert!(v[0].message.contains("allowlist (anyhow)"));
        assert_eq!(v[0].reason, "Write it yourself.");
    }

    #[test]
    fn npm_package_json() {
        let ws = tempfile::tempdir().unwrap();
        let challenges = ws.path().join("challenges");
        let app = challenges.join("20-dashboard");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(challenges.join("13-lb")).unwrap();
        std::fs::write(
            app.join("package.json"),
            r#"{"name":"dash","dependencies":{"chart.js":"^4","lb":"file:../13-lb","x":"npm:left-pad@1.0.0"},"devDependencies":{"typescript":"^5","evil":"file:/etc"}}"#,
        )
        .unwrap();
        let r = check_dependency_policy(
            &app,
            "typescript",
            &policy(PolicyKind::Allowlist, &["typescript"]),
            Some(&challenges),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        let names: Vec<&str> = r.violations.iter().map(|v| v.dependency.as_str()).collect();
        assert_eq!(names, vec!["chart.js", "evil", "left-pad"]);
        assert_eq!(r.violations[1].source, DepSource::Path);
    }

    #[test]
    fn unreadable_manifest_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let r =
            check_dependency_policy(dir.path(), "rust", &policy(PolicyKind::StdOnly, &[]), None);
        assert!(r.error.unwrap().contains("Cargo.toml"));
    }
}
