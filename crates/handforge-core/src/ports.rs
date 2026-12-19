//! Ports: traits the CLI implements with filesystem, OS and network adapters.
//!
//! `handforge-core` never performs I/O itself. A future multi-user server can
//! provide its own adapters (for example a remote progress store) and reuse the
//! domain logic unchanged.

use crate::events::{DecodedLog, Event};

pub use crate::time::Clock;

/// Errors reported by adapters, with a message that says what to do next.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PortError(pub String);

/// The append-only progress log.
pub trait ProgressStore {
    /// Loads and decodes every event.
    fn load(&self) -> Result<DecodedLog, PortError>;
    /// Appends events atomically (all or nothing) and durably.
    fn append(&self, events: &[Event]) -> Result<(), PortError>;
}

/// Where challenge content comes from (installed bundle or a local directory).
pub trait ContentSource {
    /// The content version, such as `0.1.0` (or `dev` for a local directory).
    fn version(&self) -> String;
    /// The root directory of the track inside the content.
    fn track_root(&self, track: &str) -> std::path::PathBuf;
}

/// A desktop (or other) notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// Sends notifications. Failing to notify must never fail a command.
pub trait Notifier {
    fn notify(&self, n: &Notification) -> Result<(), PortError>;
}

/// Opens and closes release issues (implemented with the `gh` CLI).
pub trait IssueTracker {
    /// Opens an issue and returns `(number, url)`.
    fn open(
        &self,
        repo: &str,
        title: &str,
        body: &str,
        labels: &[&str],
    ) -> Result<(u64, String), PortError>;
    fn close(&self, repo: &str, number: u64, comment: &str) -> Result<(), PortError>;
}

/// The git operations handforge needs.
pub trait Vcs {
    fn init_repo(&self, dir: &std::path::Path) -> Result<(), PortError>;
    /// Stages every change in the repository and commits it.
    fn commit_all(&self, dir: &std::path::Path, message: &str) -> Result<(), PortError>;
    /// Stages and commits only `paths` (relative to `dir`), leaving any other
    /// change in the working tree untouched.
    fn commit_paths(
        &self,
        dir: &std::path::Path,
        paths: &[&std::path::Path],
        message: &str,
    ) -> Result<(), PortError>;
}
