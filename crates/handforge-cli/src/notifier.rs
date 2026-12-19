//! Desktop notifications. On Linux they go over D-Bus (`notify-rust`, which
//! works with mako on Omarchy). `$HANDFORGE_NOTIFIER` replaces the adapter:
//! `file:<path>` appends each notification as a JSON line (tests), and
//! `none` behaves as if no notification service were running.

use std::io::Write;

use handforge_core::ports::{Notification, Notifier, PortError};

/// The notifier for this process.
pub fn from_env() -> Box<dyn Notifier> {
    match std::env::var("HANDFORGE_NOTIFIER").ok().as_deref() {
        Some("none") => Box::new(Unavailable),
        Some(v) if v.starts_with("file:") => Box::new(FileNotifier(v["file:".len()..].into())),
        _ => Box::new(Desktop),
    }
}

/// D-Bus desktop notifications.
pub struct Desktop;

impl Notifier for Desktop {
    #[cfg(target_os = "linux")]
    fn notify(&self, n: &Notification) -> Result<(), PortError> {
        notify_rust::Notification::new()
            .appname("handforge")
            .summary(&n.title)
            .body(&n.body)
            .show()
            .map(|_| ())
            .map_err(|e| PortError(format!("no desktop notification service: {e}")))
    }

    #[cfg(not(target_os = "linux"))]
    fn notify(&self, _n: &Notification) -> Result<(), PortError> {
        Err(PortError(
            "desktop notifications are only supported on Linux".into(),
        ))
    }
}

/// Appends notifications to a file as JSON lines.
pub struct FileNotifier(std::path::PathBuf);

impl Notifier for FileNotifier {
    fn notify(&self, n: &Notification) -> Result<(), PortError> {
        let line = serde_json::json!({"title": n.title, "body": n.body});
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)
            .and_then(|mut f| writeln!(f, "{line}"))
            .map_err(|e| PortError(format!("cannot write {}: {e}", self.0.display())))
    }
}

/// No notification service.
pub struct Unavailable;

impl Notifier for Unavailable {
    fn notify(&self, _n: &Notification) -> Result<(), PortError> {
        Err(PortError(
            "no desktop notification service is running".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends a real desktop notification. Run by hand on a desktop session:
    /// `cargo test -p handforge-cli --lib desktop_notification -- --ignored`.
    #[test]
    #[ignore = "needs a desktop notification service"]
    fn desktop_notification() {
        let n = handforge_core::notify::sample();
        Desktop
            .notify(&n)
            .expect("a notification service is running");
    }
}
