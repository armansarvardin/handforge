//! Content source resolution: the `--content` override, a local `path`
//! source, or the installed release under `$XDG_DATA_HOME/handforge/content/`.

use std::path::{Path, PathBuf};

use anyhow::Result;
use handforge_content::load::{LoadedChallenge, LoadedTrack, load_track};
use handforge_core::config::{Config, ContentSourceKind};
use handforge_core::model::Status;
use handforge_core::release::TrackEntry;

use crate::exit::usage;
use crate::workspace::{expand_tilde, home};

/// Loaded content for the configured track.
#[derive(Debug)]
pub struct Content {
    /// The content version (`dev` for a local directory without a bundle manifest).
    pub version: String,
    pub track: LoadedTrack,
}

impl Content {
    pub fn get(&self, id: &str) -> Option<&LoadedChallenge> {
        self.track.get(id)
    }

    pub fn title(&self, id: &str) -> String {
        self.get(id)
            .map_or_else(|| id.to_string(), |c| c.manifest.title.clone())
    }

    /// Track order as the release engine sees it.
    pub fn entries(&self) -> Vec<TrackEntry> {
        self.track
            .ordered()
            .into_iter()
            .map(|(c, _)| TrackEntry {
                id: c.manifest.id.clone(),
                ready: c.manifest.status == Status::Ready,
                arc: c.manifest.arc.as_ref().map(|a| (a.id.clone(), a.part)),
            })
            .collect()
    }
}

/// The directory where release bundles are installed.
pub fn data_dir() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => home()?.join(".local/share"),
    };
    Ok(base.join("handforge/content"))
}

/// Pointer file naming the active installed version.
pub const CURRENT: &str = "current";
/// Pointer file naming the version `update --rollback` restores.
pub const PREVIOUS: &str = "previous";

/// Reads a pointer file (`current` or `previous`) under the data directory.
pub fn read_pointer(name: &str) -> Result<Option<String>> {
    match std::fs::read_to_string(data_dir()?.join(name)) {
        Ok(s) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        _ => Ok(None),
    }
}

/// Writes a pointer file atomically (write a temporary file, then rename).
pub fn write_pointer(name: &str, version: &str) -> Result<()> {
    let dir = data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    std::fs::write(&tmp, format!("{version}\n"))?;
    std::fs::rename(&tmp, dir.join(name))?;
    Ok(())
}

/// The version and directory a pointer names, if that directory exists.
pub fn installed(pointer: &str) -> Result<Option<(String, PathBuf)>> {
    let Some(v) = read_pointer(pointer)? else {
        return Ok(None);
    };
    let dir = data_dir()?.join(&v);
    Ok(dir.is_dir().then_some((v, dir)))
}

/// The content root to use: the override, the configured path, or the installed release.
pub fn content_root(cfg: &Config, override_dir: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = override_dir {
        return Ok(p.to_path_buf());
    }
    match cfg.content.source {
        ContentSourceKind::Path => {
            let Some(p) = cfg.content.path.as_deref() else {
                return Err(usage(
                    "`content.source = \"path\"` needs `content.path` in handforge.toml",
                ));
            };
            expand_tilde(p)
        }
        ContentSourceKind::Release => match installed(CURRENT)? {
            Some((_, dir)) => Ok(dir),
            None => Err(usage(
                "no content is installed yet; run `handforge update` (needs network access), or use `--content <dir>`",
            )),
        },
    }
}

/// The track directory inside a content root: the root itself if it holds
/// `track.toml`, else `<root>/<track>`.
pub fn track_dir(root: &Path, track: &str) -> PathBuf {
    if root.join("track.toml").is_file() {
        root.to_path_buf()
    } else {
        root.join(track)
    }
}

/// The version recorded in a bundle's `manifest.json`, or `dev`.
pub fn version_of(root: &Path) -> String {
    let read = |p: PathBuf| -> Option<String> {
        let text = std::fs::read_to_string(p).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get("version")?.as_str().map(str::to_owned)
    };
    read(root.join("manifest.json"))
        .or_else(|| root.parent().and_then(|p| read(p.join("manifest.json"))))
        .unwrap_or_else(|| "dev".to_string())
}

/// Loads the configured track.
pub fn load(cfg: &Config, override_dir: Option<&Path>) -> Result<Content> {
    let root = content_root(cfg, override_dir)?;
    load_from(&root, &cfg.track)
}

/// Loads `track` from a content root.
pub fn load_from(root: &Path, track: &str) -> Result<Content> {
    let dir = track_dir(root, track);
    if !dir.join("track.toml").is_file() {
        return Err(usage(format!(
            "the content at {} has no track `{track}` (no track.toml)",
            root.display()
        )));
    }
    let loaded = load_track(&dir);
    if !loaded.is_usable() {
        return Err(usage(format!(
            "the track at {} cannot be loaded; run `handforge author lint {}` for details",
            dir.display(),
            dir.display()
        )));
    }
    Ok(Content {
        version: version_of(root),
        track: loaded,
    })
}
