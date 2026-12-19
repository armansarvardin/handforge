//! `handforge update [--rollback]`: install the newest compatible content
//! bundle from GitHub Releases, verified and switched over atomically.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use handforge_content::bundle::{
    self, ContentDiff, ContentIndex, INDEX_FILE, SUPPORTED_SCHEMAS, parse_version, tarball_name,
};
use handforge_content::load::load_track;
use handforge_core::config::{Config, ContentSourceKind, DEFAULT_CONTENT_REPO};
use handforge_core::ports::ProgressStore;
use handforge_core::progress::Progress;

use crate::cli::{Global, UpdateArgs};
use crate::content::{self, CURRENT, PREVIOUS, data_dir, installed, write_pointer};
use crate::exit::refused;
use crate::releases;
use crate::store::FileStore;
use crate::workspace;

/// What an install attempt did.
#[derive(Debug)]
pub enum Outcome {
    UpToDate {
        version: String,
        newer_incompatible: Option<String>,
    },
    Installed {
        from: Option<String>,
        to: String,
        diff: Option<ContentDiff>,
        newer_incompatible: Option<String>,
    },
}

/// Removes a directory on drop unless disarmed.
struct Cleanup(Option<PathBuf>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_dir_all(p);
        }
    }
}

/// Downloads, verifies and activates the newest content release of `repo`
/// whose schema this handforge supports. On any failure the installed content
/// stays active and unchanged.
pub fn install_latest(repo: &str) -> Result<Outcome, String> {
    let releases = releases::list(repo)?;
    let mut newer_incompatible = None;
    let mut pick = None;
    for r in &releases {
        let Some(url) = r.assets.get(INDEX_FILE) else {
            continue;
        };
        let bytes = releases::get_small(url)?;
        let idx: ContentIndex = serde_json::from_slice(&bytes)
            .map_err(|e| format!("content {} has an invalid {INDEX_FILE}: {e}", r.version))?;
        if SUPPORTED_SCHEMAS.contains(&idx.schema) {
            pick = Some((r.clone(), idx));
            break;
        }
        if idx.schema > *SUPPORTED_SCHEMAS.end() && newer_incompatible.is_none() {
            newer_incompatible = Some(r.version.clone());
        }
    }
    let Some((release, idx)) = pick else {
        return Err(match newer_incompatible {
            Some(v) => format!("content {v} needs a newer handforge; upgrade the CLI"),
            None => format!("{repo} has no content release yet"),
        });
    };
    let current = installed(CURRENT).map_err(|e| e.to_string())?;
    if current.as_ref().is_some_and(|(v, _)| *v == release.version) {
        return Ok(Outcome::UpToDate {
            version: release.version,
            newer_incompatible,
        });
    }
    let name = tarball_name(&release.version);
    let url = release
        .assets
        .get(&name)
        .ok_or_else(|| format!("content release {} has no {name} asset", release.version))?;

    let data = data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&data).map_err(|e| format!("cannot create {}: {e}", data.display()))?;
    let tmp = data.join(format!(
        ".download-{}-{}",
        release.version,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut cleanup = Cleanup(Some(tmp.clone()));

    let tarball = tmp.join(&name);
    releases::download(url, &tarball)?;
    let unpacked = tmp.join("content");
    bundle::unpack(&tarball, &unpacked)?;
    let manifest = bundle::verify(&unpacked)?;
    if manifest.version != release.version || manifest.schema != idx.schema {
        return Err(format!(
            "the bundle says version {} schema {}, but the release says version {} schema {}",
            manifest.version, manifest.schema, release.version, idx.schema
        ));
    }

    let target = data.join(&release.version);
    if target.exists() {
        fs::remove_dir_all(&target)
            .map_err(|e| format!("cannot replace {}: {e}", target.display()))?;
    }
    fs::rename(&unpacked, &target)
        .map_err(|e| format!("cannot install {}: {e}", target.display()))?;
    if let Some(p) = cleanup.0.take() {
        let _ = fs::remove_dir_all(p);
    }

    // The `current` pointer is written last: that is the switch-over.
    if let Some((old, _)) = &current {
        write_pointer(PREVIOUS, old).map_err(|e| e.to_string())?;
    }
    write_pointer(CURRENT, &release.version).map_err(|e| e.to_string())?;
    prune(&data);

    let diff = current
        .as_ref()
        .and_then(|(_, dir)| bundle::read_manifest(dir).ok())
        .map(|old| bundle::diff(&old, &manifest));
    Ok(Outcome::Installed {
        from: current.map(|(v, _)| v),
        to: release.version,
        diff,
        newer_incompatible,
    })
}

/// Removes installed versions other than `current` and `previous`.
fn prune(data: &Path) {
    let keep: Vec<String> = [CURRENT, PREVIOUS]
        .iter()
        .filter_map(|p| content::read_pointer(p).ok().flatten())
        .collect();
    let Ok(rd) = fs::read_dir(data) else { return };
    for e in rd.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        if parse_version(&name).is_some() && !keep.contains(&name) && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// The daily content check of `handforge tick` (`content.auto_update`): at
/// most once every 24 hours, tracked in `.handforge/cache/update-check`. It
/// installs with the same verification and atomic switch-over as `update`.
/// Returns a line to log, or `None` when no check was due. Never fails.
pub fn auto_update(g: &Global, now: jiff::Timestamp) -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    let root = workspace::discover(g.workspace.as_deref(), &cwd).ok()?;
    let ws = workspace::load(&root).ok()?;
    let cfg = &ws.config;
    if !cfg.content.auto_update
        || cfg.content.source == ContentSourceKind::Path
        || g.content.is_some()
    {
        return None;
    }
    let stamp = root.join(".handforge/cache/update-check");
    let last = fs::read_to_string(&stamp)
        .ok()
        .and_then(|t| t.trim().parse::<jiff::Timestamp>().ok());
    if last.is_some_and(|t| now.duration_since(t) < handforge_core::time::DAY) {
        return None;
    }
    let _ = fs::create_dir_all(stamp.parent().expect("has a parent"));
    let _ = fs::write(&stamp, format!("{now}\n"));
    Some(match install_latest(&cfg.content.repo) {
        Ok(Outcome::Installed { from, to, .. }) => match from {
            Some(f) => format!("installed content {to} (was {f})"),
            None => format!("installed content {to}"),
        },
        Ok(Outcome::UpToDate { version, .. }) => format!("content {version} is up to date"),
        Err(e) => format!("content update check failed, keeping the installed content: {e}"),
    })
}

/// The workspace configuration and progress, if a workspace can be found.
fn workspace_context(g: &Global) -> (Option<Config>, Progress) {
    let Ok(cwd) = std::env::current_dir() else {
        return (None, Progress::default());
    };
    let Ok(root) = workspace::discover(g.workspace.as_deref(), &cwd) else {
        return (None, Progress::default());
    };
    let Ok(ws) = workspace::load(&root) else {
        return (None, Progress::default());
    };
    let progress = FileStore::in_workspace(&root)
        .load()
        .map(|log| Progress::from_events(&log.events))
        .unwrap_or_default();
    (Some(ws.config), progress)
}

fn titles(dir: &Path) -> std::collections::BTreeMap<(String, String), String> {
    let mut out = std::collections::BTreeMap::new();
    if let Ok(tracks) = bundle::track_dirs(dir) {
        for (prefix, tdir) in tracks {
            for c in load_track(&tdir).challenges {
                out.insert(
                    (prefix.clone(), c.manifest.id.clone()),
                    c.manifest.title.clone(),
                );
            }
        }
    }
    out
}

/// Prints the change summary. Locked challenges show titles only.
pub fn print_summary(
    diff: &ContentDiff,
    old_dir: Option<&Path>,
    new_dir: &Path,
    progress: &Progress,
) {
    let new_titles = titles(new_dir);
    let old_titles = old_dir.map(titles).unwrap_or_default();
    let title = |k: &(String, String)| {
        new_titles
            .get(k)
            .or_else(|| old_titles.get(k))
            .cloned()
            .unwrap_or_else(|| k.1.clone())
    };
    if diff.added.is_empty() && diff.changed.is_empty() && diff.removed.is_empty() {
        println!("no challenge changed");
        return;
    }
    for k in &diff.added {
        println!("  added:   {}", title(k));
    }
    for c in &diff.changed {
        let k = (c.track.clone(), c.id.clone());
        match progress.get(&c.id) {
            Some(cp) => {
                let parts: Vec<&str> = c.parts.iter().copied().collect();
                let mut line = format!(
                    "  changed: {} (`{}`): {}",
                    title(&k),
                    c.id,
                    parts.join(", ")
                );
                if cp.started.is_some() && c.parts.contains("documents") {
                    line.push_str(&format!(
                        "; refresh your copy with `handforge start {} --refresh-docs`",
                        c.id
                    ));
                }
                println!("{line}");
            }
            None => println!("  changed: {}", title(&k)),
        }
    }
    for k in &diff.removed {
        println!("  removed: {}", title(k));
    }
}

pub fn run(g: &Global, a: UpdateArgs) -> Result<ExitCode> {
    let (cfg, progress) = workspace_context(g);
    if a.rollback {
        return rollback();
    }
    if let Some(c) = &cfg
        && c.content.source == ContentSourceKind::Path
    {
        println!(
            "content comes from a local directory (content.source = \"path\", {}); `handforge update` manages release bundles only, so update that directory instead",
            c.content.path.as_deref().unwrap_or("?")
        );
        return Ok(ExitCode::SUCCESS);
    }
    let repo = cfg
        .as_ref()
        .map_or(DEFAULT_CONTENT_REPO, |c| c.content.repo.as_str())
        .to_string();
    let old = installed(CURRENT)?;
    match install_latest(&repo).map_err(refused)? {
        Outcome::UpToDate {
            version,
            newer_incompatible,
        } => {
            println!("content {version} is up to date");
            if let Some(v) = newer_incompatible {
                println!(
                    "content {v} is available but needs a newer handforge; upgrade the CLI to get it"
                );
            }
        }
        Outcome::Installed {
            from,
            to,
            diff,
            newer_incompatible,
        } => {
            match &from {
                Some(f) => println!(
                    "installed content {to} (was {f}); `handforge update --rollback` restores {f}"
                ),
                None => println!("installed content {to}"),
            }
            if let Some(d) = diff {
                let new_dir = data_dir()?.join(&to);
                let old_dir = old.as_ref().map(|(_, d)| d.as_path());
                print_summary(&d, old_dir.filter(|p| p.exists()), &new_dir, &progress);
            }
            if let Some(v) = newer_incompatible {
                println!(
                    "content {v} is available but needs a newer handforge; upgrade the CLI to get it"
                );
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn rollback() -> Result<ExitCode> {
    let Some((prev, _)) = installed(PREVIOUS)? else {
        return Err(refused(
            "there is no previous content version to roll back to",
        ));
    };
    let current = installed(CURRENT)?;
    write_pointer(CURRENT, &prev)?;
    if let Some((cur, _)) = &current {
        write_pointer(PREVIOUS, cur)?;
    }
    println!(
        "content {prev} is active again{}",
        current
            .map(|(c, _)| format!(
                " (was {c}); `handforge update` installs the newest version again"
            ))
            .unwrap_or_default()
    );
    Ok(ExitCode::SUCCESS)
}
