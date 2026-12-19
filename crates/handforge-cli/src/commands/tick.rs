//! `handforge tick`: the hourly background run (systemd timer). It checks for
//! new content once a day, processes due releases, announces each unlock
//! once, notifies once about a held release and on the day a pause ends, and
//! keeps the GitHub release issues in sync. It exits 0 when no notification
//! service is running: the releases are still recorded and logged.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use handforge_core::events::{EventKind, HeldReason};
use handforge_core::notify;
use handforge_core::ports::{Notification, Notifier};
use handforge_core::release::{self, NextRelease};

use crate::cli::Global;
use crate::session::Session;

/// Appends to `.handforge/logs/tick.log` and echoes to stderr (the journal,
/// under systemd).
pub struct TickLog {
    path: PathBuf,
    now: jiff::Timestamp,
}

impl TickLog {
    pub fn new(s: &Session) -> TickLog {
        TickLog {
            path: s.ws.root.join(".handforge/logs/tick.log"),
            now: s.now,
        }
    }

    pub fn line(&self, msg: &str) {
        eprintln!("tick: {msg}");
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "{} {msg}", self.now);
        }
    }
}

/// The notifications `tick` still owes, as `(reference, notification)`.
pub fn pending(s: &Session) -> Result<Vec<(String, Notification)>> {
    let p = s.progress();
    let sent: &BTreeSet<String> = &p.notifications;
    let mut out = Vec::new();
    for c in p.challenges.iter().filter(|c| c.is_active()) {
        let r = format!("unlock:{}", c.id);
        if sent.contains(&r) {
            continue;
        }
        if let Some(f) = crate::issues::facts(s, c) {
            out.push((r, notify::release(&f)));
        }
    }
    let cfg = s.release_config()?;
    let st = s.state();
    if let NextRelease::Held { reason, challenge } =
        release::next_release(&cfg, &s.entries(), &st, s.now)
    {
        let (key, n) = match reason {
            HeldReason::AtLimit => (
                "limit",
                notify::held_at_limit(&challenge, &s.content.title(&challenge), cfg.max_active),
            ),
            HeldReason::ContentNotReady => ("content", notify::held_content_not_ready(&challenge)),
        };
        let r = format!("held:{key}:{challenge}");
        if !sent.contains(&r) {
            out.push((r, n));
        }
    }
    // On the day a pause ends.
    for pause in &st.pauses {
        let Some(until) = pause.until else { continue };
        if until > s.now || s.now.duration_since(until) >= handforge_core::time::DAY {
            continue;
        }
        let r = format!("pause-end:{until}");
        if !sent.contains(&r) {
            let next = super::schedule::describe_next(s)?;
            out.push((r, notify::pause_ended(&capitalize(&next))));
        }
    }
    Ok(out)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Sends what is owed through `notifier` and records each delivery. An
/// undeliverable notification is logged and tried again on the next run.
pub fn deliver(s: &mut Session, notifier: &dyn Notifier, log: &TickLog) -> Result<usize> {
    if !s.ws.config.notify.desktop {
        return Ok(0);
    }
    let mut sent = 0;
    for (reference, n) in pending(s)? {
        match notifier.notify(&n) {
            Ok(()) => {
                s.append(vec![EventKind::NotificationSent {
                    channel: "desktop".into(),
                    reference: reference.clone(),
                }])?;
                log.line(&format!("notified: {} ({reference})", n.title));
                sent += 1;
            }
            Err(e) => log.line(&format!("{} ({reference}); not shown: {e}", n.title)),
        }
    }
    Ok(sent)
}

pub fn run(g: &Global) -> Result<ExitCode> {
    // New content first, so a challenge published before its slot is ready
    // when the slot is processed below.
    let now = crate::clock::now()?;
    let update = super::update::auto_update(g, now);
    // Opening the session processes due releases.
    let mut s = Session::open(g)?;
    let log = TickLog::new(&s);
    if let Some(u) = update {
        log.line(&u);
    }
    let notifier = crate::notifier::from_env();
    deliver(&mut s, notifier.as_ref(), &log)?;
    for w in crate::issues::sync(&mut s) {
        log.line(&w);
    }
    let stamp = s.ws.root.join(".handforge/cache/last-tick");
    if let Some(dir) = stamp.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(stamp, format!("{}\n", s.now));
    Ok(ExitCode::SUCCESS)
}
