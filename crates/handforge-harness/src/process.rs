//! Process supervision.
//!
//! Every process the harness starts (the build, the learner's program, its
//! server) runs in its own process group. When a case ends, times out or the
//! run is interrupted, the whole group gets `SIGTERM`, then `SIGKILL` after
//! [`KILL_GRACE`]. A global registry of live groups and case directories lets
//! [`interrupt`] clean up from a Ctrl-C handler thread.
//!
//! No `unsafe` is needed: groups are created with
//! [`std::os::unix::process::CommandExt::process_group`] and signalled with
//! `nix::sys::signal::killpg`. On non-Unix targets the harness falls back to
//! killing the direct child only.

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::HarnessError;

/// How long a process group gets between `SIGTERM` and `SIGKILL`.
pub const KILL_GRACE: Duration = Duration::from_millis(500);

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static LIVE_GROUPS: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());
static LIVE_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops the current run: marks it interrupted (running cases stop at their
/// next check and clean up), then terminates every live process group the
/// harness started — `SIGTERM`, then `SIGKILL` after 500 ms.
///
/// Safe to call from a signal-handling thread such as the one `ctrlc` runs.
/// Blocks for at most about [`KILL_GRACE`].
pub fn interrupt() {
    INTERRUPTED.store(true, Ordering::SeqCst);
    let groups: Vec<u32> = lock(&LIVE_GROUPS).iter().copied().collect();
    terminate_groups(&groups);
}

/// Whether [`interrupt`] was called (and not cleared since).
pub fn is_interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Clears the interrupted flag, for a long-lived caller that wants to run
/// again after an interruption.
pub fn clear_interrupt() {
    INTERRUPTED.store(false, Ordering::SeqCst);
}

/// Process group ids the harness started that are still being supervised.
pub fn live_process_groups() -> Vec<u32> {
    lock(&LIVE_GROUPS).iter().copied().collect()
}

/// Installs a Ctrl-C handler: the first Ctrl-C calls [`interrupt`] (the run
/// then returns [`HarnessError::Interrupted`] after cleaning up); a second
/// Ctrl-C kills everything, removes the case directories and exits with
/// status 130 at once.
///
/// Call this once, early in `main`. A program that needs its own handler can
/// call [`interrupt`] from it instead.
pub fn install_interrupt_handler() -> Result<(), HarnessError> {
    ctrlc::try_set_handler(|| {
        if is_interrupted() {
            force_cleanup();
            std::process::exit(130);
        }
        interrupt();
    })
    .map_err(|e| HarnessError::Signal(e.to_string()))
}

/// `SIGKILL`s every live group and removes every live case directory.
fn force_cleanup() {
    let groups: Vec<u32> = lock(&LIVE_GROUPS).iter().copied().collect();
    for g in groups {
        sys::signal_group(g, sys::Sig::Kill);
    }
    let dirs: Vec<PathBuf> = lock(&LIVE_DIRS).drain(..).collect();
    for d in dirs {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Sends `SIGTERM` to the groups, waits up to [`KILL_GRACE`] for them to
/// disappear, then `SIGKILL`s the rest.
fn terminate_groups(groups: &[u32]) {
    let alive: Vec<u32> = groups
        .iter()
        .copied()
        .filter(|g| sys::group_alive(*g))
        .collect();
    if alive.is_empty() {
        return;
    }
    for &g in &alive {
        sys::signal_group(g, sys::Sig::Term);
    }
    let start = Instant::now();
    while start.elapsed() < KILL_GRACE {
        if alive.iter().all(|g| !sys::group_alive(*g)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    for &g in &alive {
        sys::signal_group(g, sys::Sig::Kill);
    }
}

#[cfg(unix)]
mod sys {
    use nix::errno::Errno;
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;

    pub(super) enum Sig {
        Term,
        Kill,
    }

    pub(super) fn signal_group(pgid: u32, sig: Sig) {
        let sig = match sig {
            Sig::Term => Signal::SIGTERM,
            Sig::Kill => Signal::SIGKILL,
        };
        let _ = killpg(Pid::from_raw(pgid as i32), sig);
    }

    /// Whether any process (including a zombie) is still in the group.
    pub(super) fn group_alive(pgid: u32) -> bool {
        !matches!(killpg(Pid::from_raw(pgid as i32), None), Err(Errno::ESRCH))
    }

    pub(super) fn configure(cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
}

#[cfg(not(unix))]
mod sys {
    pub(super) enum Sig {
        Term,
        Kill,
    }

    pub(super) fn signal_group(_pgid: u32, _sig: Sig) {}

    pub(super) fn group_alive(_pgid: u32) -> bool {
        false
    }

    pub(super) fn configure(_cmd: &mut std::process::Command) {}
}

/// Describes an exit status for people: `exit code 2`, `killed by signal 9 (SIGKILL)`.
pub(crate) fn describe_status(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            let name = nix::sys::signal::Signal::try_from(sig)
                .map(|s| format!(" ({})", s.as_str()))
                .unwrap_or_default();
            return format!("killed by signal {sig}{name}");
        }
    }
    "an unknown status".to_string()
}

/// How a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waited {
    Exited(ExitStatus),
    TimedOut,
    Interrupted,
}

/// A supervised child process and its process group.
pub(crate) struct Proc {
    child: Child,
    pgid: u32,
    status: Option<ExitStatus>,
    done: bool,
}

impl Proc {
    /// Spawns `cmd` in a new process group and registers the group.
    /// Configure stdio on `cmd` before calling.
    pub(crate) fn spawn(mut cmd: Command) -> io::Result<Proc> {
        if is_interrupted() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the run was interrupted",
            ));
        }
        sys::configure(&mut cmd);
        let child = cmd.spawn()?;
        let pgid = child.id();
        lock(&LIVE_GROUPS).insert(pgid);
        Ok(Proc {
            child,
            pgid,
            status: None,
            done: false,
        })
    }

    #[cfg(test)]
    pub(crate) fn pid(&self) -> u32 {
        self.pgid
    }

    pub(crate) fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    pub(crate) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub(crate) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// The exit status, if the process has exited.
    pub(crate) fn try_status(&mut self) -> Option<ExitStatus> {
        if self.status.is_none() {
            self.status = self.child.try_wait().ok().flatten();
        }
        self.status
    }

    /// Waits for the process to exit, until `deadline` or an interruption.
    pub(crate) fn wait_until(&mut self, deadline: Instant) -> Waited {
        let mut nap = Duration::from_millis(1);
        loop {
            if let Some(s) = self.try_status() {
                return Waited::Exited(s);
            }
            if is_interrupted() {
                return Waited::Interrupted;
            }
            let now = Instant::now();
            if now >= deadline {
                return Waited::TimedOut;
            }
            std::thread::sleep(nap.min(deadline - now));
            nap = (nap * 2).min(Duration::from_millis(20));
        }
    }

    /// Terminates the whole process group (`SIGTERM`, then `SIGKILL` after
    /// [`KILL_GRACE`]), reaps the child and unregisters the group. Idempotent.
    pub(crate) fn terminate(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        #[cfg(unix)]
        {
            if sys::group_alive(self.pgid) {
                sys::signal_group(self.pgid, sys::Sig::Term);
                let start = Instant::now();
                loop {
                    let _ = self.try_status();
                    if !sys::group_alive(self.pgid) {
                        break;
                    }
                    if start.elapsed() >= KILL_GRACE {
                        sys::signal_group(self.pgid, sys::Sig::Kill);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = self.child.kill();
        }
        if self.status.is_none() {
            self.status = self.child.wait().ok();
        }
        lock(&LIVE_GROUPS).remove(&self.pgid);
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.terminate();
    }
}

/// Which end of a stream to keep when it exceeds the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    Head,
    Tail,
}

#[derive(Default)]
struct CapBuf {
    bytes: Vec<u8>,
    total: u64,
}

/// A captured stream, read on a background thread into a capped buffer.
pub(crate) struct Capture {
    buf: Arc<Mutex<CapBuf>>,
    done: Receiver<()>,
    keep: Keep,
    cap: usize,
}

/// What a [`Capture`] collected.
#[derive(Debug, Clone, Default)]
pub(crate) struct Captured {
    pub bytes: Vec<u8>,
    pub total: u64,
}

impl Captured {
    pub(crate) fn truncated(&self) -> bool {
        self.total > self.bytes.len() as u64
    }
}

impl Capture {
    pub(crate) fn spawn<R: Read + Send + 'static>(
        mut reader: R,
        keep: Keep,
        cap: usize,
    ) -> Capture {
        let buf = Arc::new(Mutex::new(CapBuf::default()));
        let (tx, done) = mpsc::channel();
        let shared = Arc::clone(&buf);
        std::thread::spawn(move || {
            let mut chunk = vec![0u8; 16 * 1024];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let mut b = lock(&shared);
                        b.total += n as u64;
                        match keep {
                            Keep::Head => {
                                let room = cap.saturating_sub(b.bytes.len());
                                b.bytes.extend_from_slice(&chunk[..n.min(room)]);
                            }
                            Keep::Tail => {
                                b.bytes.extend_from_slice(&chunk[..n]);
                                if b.bytes.len() > cap * 2 {
                                    let cut = b.bytes.len() - cap;
                                    b.bytes.drain(..cut);
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = tx.send(());
        });
        Capture {
            buf,
            done,
            keep,
            cap,
        }
    }

    /// Waits up to `wait` for end of stream, then returns what was captured.
    pub(crate) fn finish(&self, wait: Duration) -> Captured {
        let _ = self.done.recv_timeout(wait);
        let b = lock(&self.buf);
        let mut bytes = b.bytes.clone();
        if self.keep == Keep::Tail && bytes.len() > self.cap {
            bytes.drain(..bytes.len() - self.cap);
        }
        Captured {
            bytes,
            total: b.total,
        }
    }
}

/// A case's temporary directory, registered for cleanup on a forced exit and
/// removed when dropped.
pub(crate) struct CaseDir {
    dir: Option<tempfile::TempDir>,
    path: PathBuf,
}

impl CaseDir {
    pub(crate) fn new() -> io::Result<CaseDir> {
        let dir = tempfile::Builder::new()
            .prefix("handforge-case-")
            .tempdir()?;
        let path = std::fs::canonicalize(dir.path())?;
        lock(&LIVE_DIRS).push(path.clone());
        Ok(CaseDir {
            dir: Some(dir),
            path,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for CaseDir {
    fn drop(&mut self) {
        lock(&LIVE_DIRS).retain(|p| p != &self.path);
        if let Some(d) = self.dir.take() {
            let _ = d.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[cfg(unix)]
    #[test]
    fn terminate_kills_the_whole_group() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("sleep 30 & sleep 30; wait");
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut p = Proc::spawn(cmd).unwrap();
        let pg = p.pid();
        assert!(live_process_groups().contains(&pg));
        assert_eq!(
            p.wait_until(Instant::now() + Duration::from_millis(50)),
            Waited::TimedOut
        );
        let t = Instant::now();
        p.terminate();
        assert!(t.elapsed() < Duration::from_secs(2));
        assert!(!live_process_groups().contains(&pg));
        // Every member got SIGTERM; give the reparented sleeper a moment to be reaped.
        let deadline = Instant::now() + Duration::from_secs(2);
        while sys::group_alive(pg) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!sys::group_alive(pg));
    }

    #[cfg(unix)]
    #[test]
    fn sigterm_ignorers_get_sigkill_after_the_grace_period() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg("trap '' TERM; while :; do sleep 0.05; done");
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut p = Proc::spawn(cmd).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        p.terminate();
        let took = t.elapsed();
        assert!(took >= KILL_GRACE, "{took:?}");
        assert!(took < KILL_GRACE + Duration::from_secs(2), "{took:?}");
        assert!(describe_status(&p.status.unwrap()).contains("signal 9"));
    }

    #[test]
    fn capture_head_and_tail() {
        let data: Vec<u8> = (0..100u8).collect();
        let c = Capture::spawn(io::Cursor::new(data.clone()), Keep::Head, 10);
        let got = c.finish(Duration::from_secs(1));
        assert_eq!(got.bytes, data[..10]);
        assert!(got.truncated());
        let c = Capture::spawn(io::Cursor::new(data.clone()), Keep::Tail, 10);
        let got = c.finish(Duration::from_secs(1));
        assert_eq!(got.bytes, data[90..]);
        assert_eq!(got.total, 100);
    }

    #[test]
    fn case_dir_is_removed() {
        let d = CaseDir::new().unwrap();
        let p = d.path().to_path_buf();
        assert!(p.exists());
        drop(d);
        assert!(!p.exists());
    }
}
