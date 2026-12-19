//! Workspace discovery and configuration loading.

use std::path::{Path, PathBuf};

use anyhow::Result;
use handforge_core::config::{Config, Defaults};

use crate::exit::usage;

/// The configuration file at the workspace root.
pub const CONFIG_FILE: &str = "handforge.toml";
/// Overrides the default workspace location.
pub const WORKSPACE_ENV: &str = "HANDFORGE_WORKSPACE";

/// A loaded workspace.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    pub config: Config,
}

impl Workspace {
    pub fn challenges_dir(&self) -> PathBuf {
        self.root.join("challenges")
    }

    /// `path` relative to the workspace root, with `/` separators.
    pub fn rel(&self, path: &Path) -> String {
        let p = path.strip_prefix(&self.root).unwrap_or(path);
        p.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// `$HOME`, or an error.
pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| usage("HOME is not set"))
}

/// The default workspace path, `~/handforge`.
pub fn default_path() -> Result<PathBuf> {
    Ok(home()?.join("handforge"))
}

/// Expands a leading `~/`.
pub fn expand_tilde(p: &str) -> Result<PathBuf> {
    if p == "~" {
        return home();
    }
    match p.strip_prefix("~/") {
        Some(rest) => Ok(home()?.join(rest)),
        None => Ok(PathBuf::from(p)),
    }
}

pub fn is_workspace(dir: &Path) -> bool {
    dir.join(CONFIG_FILE).is_file()
}

/// Finds the workspace: an explicit `--workspace`, then upward from `cwd`,
/// then `HANDFORGE_WORKSPACE`, then `~/handforge`.
pub fn discover(explicit: Option<&Path>, cwd: &Path) -> Result<PathBuf> {
    if let Some(p) = explicit {
        if is_workspace(p) {
            return Ok(absolute(p));
        }
        return Err(usage(format!(
            "{} is not a handforge workspace (no {CONFIG_FILE}); run `handforge init {}` to create one",
            p.display(),
            p.display()
        )));
    }
    let start = absolute(cwd);
    for dir in start.ancestors() {
        if is_workspace(dir) {
            return Ok(dir.to_path_buf());
        }
    }
    if let Some(env) = std::env::var_os(WORKSPACE_ENV).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env);
        if is_workspace(&p) {
            return Ok(absolute(&p));
        }
    }
    if let Ok(p) = default_path()
        && is_workspace(&p)
    {
        return Ok(p);
    }
    Err(usage(
        "no handforge workspace found here, in HANDFORGE_WORKSPACE or at ~/handforge; run `handforge init` to create one",
    ))
}

/// Defaults that depend on the machine (the system time zone).
pub fn machine_defaults() -> Defaults {
    Defaults {
        timezone: system_timezone(),
    }
}

/// The system's IANA time zone name, or `UTC`.
pub fn system_timezone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .filter(|n| !n.is_empty() && *n != "Etc/Unknown")
        .unwrap_or("UTC")
        .to_string()
}

/// Loads and validates the workspace at `root`.
pub fn load(root: &Path) -> Result<Workspace> {
    let path = root.join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| usage(format!("cannot read {}: {e}", path.display())))?;
    let config = Config::parse(&text, &machine_defaults()).map_err(|e| usage(e.to_string()))?;
    Ok(Workspace {
        root: root.to_path_buf(),
        config,
    })
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}
