//! The file-backed progress store: `.handforge/progress.jsonl`.
//!
//! Appends take an exclusive advisory lock on the file, write every line of a
//! batch in one `write`, and `fsync` before releasing the lock. The log is never
//! rewritten. The workspace `.gitattributes` marks it `merge=union`, so logs that
//! diverged on two machines merge by concatenation, and replay sorts by `(ts, id)`
//! and drops duplicate ids.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use handforge_core::events::{DecodedLog, Event, decode_log, encode};
use handforge_core::ports::{PortError, ProgressStore};

/// The progress log path, relative to the workspace root.
pub const PROGRESS_REL: &str = ".handforge/progress.jsonl";

#[derive(Debug, Clone)]
pub struct FileStore {
    path: PathBuf,
    /// How the path is shown in errors (relative to the workspace).
    shown: String,
}

impl FileStore {
    /// The store of the workspace at `root`.
    pub fn in_workspace(root: &Path) -> FileStore {
        FileStore {
            path: root.join(PROGRESS_REL),
            shown: PROGRESS_REL.to_string(),
        }
    }

    pub fn at(path: PathBuf) -> FileStore {
        let shown = path.display().to_string();
        FileStore { path, shown }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn err(&self, what: &str, e: std::io::Error) -> PortError {
        PortError(format!("cannot {what} {}: {e}", self.shown))
    }
}

impl ProgressStore for FileStore {
    fn load(&self) -> Result<DecodedLog, PortError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(self.err("read", e)),
        };
        decode_log(&text).map_err(|e| {
            PortError(format!(
                "line {} of {} is corrupt: {}. The file was not changed; fix or remove that line (git history has earlier versions)",
                e.line, self.shown, e.message
            ))
        })
    }

    fn append(&self, events: &[Event]) -> Result<(), PortError> {
        if events.is_empty() {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| self.err("create the directory of", e))?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&self.path)
            .map_err(|e| self.err("open", e))?;
        file.lock().map_err(|e| self.err("lock", e))?;
        let mut buf = String::new();
        if !ends_with_newline(&mut file).map_err(|e| self.err("read", e))? {
            // A previous write was cut off; keep that line intact and start a new one.
            buf.push('\n');
        }
        for e in events {
            buf.push_str(&encode(e));
            buf.push('\n');
        }
        let result = file
            .write_all(buf.as_bytes())
            .and_then(|()| file.sync_all());
        let _ = file.unlock();
        result.map_err(|e| self.err("write", e))
    }
}

/// True if the file is empty or its last byte is `\n`.
fn ends_with_newline(file: &mut File) -> std::io::Result<bool> {
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(true);
    }
    file.seek(SeekFrom::Start(len - 1))?;
    let mut b = [0u8; 1];
    file.read_exact(&mut b)?;
    Ok(b[0] == b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;
    use handforge_core::events::{EVENT_SCHEMA, EventKind, replay_order};
    use std::process::Command;

    fn ev(id: &str, ts: &str, hint: u32) -> Event {
        Event {
            v: EVENT_SCHEMA,
            id: id.into(),
            ts: ts.parse().unwrap(),
            learner: "lrn_test".into(),
            kind: EventKind::HintRevealed {
                challenge: "jq-lite".into(),
                milestone: "m1".into(),
                hint,
            },
        }
    }

    #[test]
    fn missing_log_is_empty() {
        let t = tempfile::tempdir().unwrap();
        let s = FileStore::in_workspace(t.path());
        assert!(s.load().unwrap().events.is_empty());
    }

    #[test]
    fn append_then_load_round_trips() {
        let t = tempfile::tempdir().unwrap();
        let s = FileStore::in_workspace(t.path());
        s.append(&[ev("01A", "2027-01-02T10:00:00Z", 1)]).unwrap();
        s.append(&[
            ev("01B", "2027-01-02T10:00:01Z", 2),
            ev("01C", "2027-01-02T10:00:02Z", 3),
        ])
        .unwrap();
        let log = s.load().unwrap();
        assert_eq!(log.events.len(), 3);
        assert_eq!(fs::read_to_string(s.path()).unwrap().lines().count(), 3);
    }

    #[test]
    fn concurrent_appends_keep_every_line_whole() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().to_path_buf();
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let root = root.clone();
                std::thread::spawn(move || {
                    let s = FileStore::in_workspace(&root);
                    for i in 0..25 {
                        let id = format!("01T{n:02}{i:03}");
                        s.append(&[ev(&id, "2027-01-02T10:00:00Z", i)]).unwrap();
                    }
                })
            })
            .collect();
        for th in threads {
            th.join().unwrap();
        }
        let log = FileStore::in_workspace(&root).load().unwrap();
        assert_eq!(log.events.len(), 200);
    }

    #[test]
    fn corrupt_line_names_the_line_and_leaves_the_file() {
        let t = tempfile::tempdir().unwrap();
        let s = FileStore::in_workspace(t.path());
        let mut lines = Vec::new();
        for i in 0..13 {
            lines.push(encode(&ev(
                &format!("01L{i:03}"),
                "2027-01-02T10:00:00Z",
                1,
            )));
        }
        lines.push("{not json".into());
        let text = lines.join("\n") + "\n";
        fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        fs::write(s.path(), &text).unwrap();
        let err = s.load().unwrap_err().0;
        assert!(
            err.contains("line 14 of .handforge/progress.jsonl"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(s.path()).unwrap(), text);
    }

    #[test]
    fn truncated_last_line_is_not_glued_to_the_next_append() {
        let t = tempfile::tempdir().unwrap();
        let s = FileStore::in_workspace(t.path());
        s.append(&[ev("01A", "2027-01-02T10:00:00Z", 1)]).unwrap();
        let mut f = OpenOptions::new().append(true).open(s.path()).unwrap();
        f.write_all(b"{\"v\":1,\"id\":").unwrap();
        s.append(&[ev("01B", "2027-01-02T10:00:01Z", 2)]).unwrap();
        let err = s.load().unwrap_err().0;
        assert!(err.contains("line 2 of"), "{err}");
        let text = fs::read_to_string(s.path()).unwrap();
        assert_eq!(text.lines().count(), 3);
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn union_merge_of_diverged_logs_replays_correctly() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        git(root, &["init", "-q", "-b", "main"]);
        fs::write(
            root.join(".gitattributes"),
            ".handforge/progress.jsonl merge=union\n",
        )
        .unwrap();
        let s = FileStore::in_workspace(root);
        s.append(&[ev("01BASE", "2027-01-02T10:00:00Z", 1)])
            .unwrap();
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "base"]);

        // Laptop: one event on a branch.
        git(root, &["checkout", "-q", "-b", "laptop"]);
        s.append(&[ev("01LAPTOP", "2027-01-05T08:00:00Z", 3)])
            .unwrap();
        git(root, &["commit", "-q", "-am", "laptop"]);

        // Desktop: an earlier event on main.
        git(root, &["checkout", "-q", "main"]);
        s.append(&[ev("01DESK", "2027-01-04T20:00:00Z", 2)])
            .unwrap();
        git(root, &["commit", "-q", "-am", "desktop"]);

        git(root, &["merge", "-q", "--no-edit", "laptop"]);
        let log = s.load().unwrap();
        let ordered: Vec<String> = replay_order(&log.events)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ordered, ["01BASE", "01DESK", "01LAPTOP"]);
    }
}
