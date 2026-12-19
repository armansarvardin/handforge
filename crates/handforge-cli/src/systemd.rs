//! The systemd user timer that runs `handforge tick` hourly.
//! `$HANDFORGE_SYSTEMCTL` replaces `systemctl` (tests use a fake).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const SERVICE: &str = "handforge-tick.service";
pub const TIMER: &str = "handforge-tick.timer";

/// `$XDG_CONFIG_HOME/systemd/user`, or `~/.config/systemd/user`.
pub fn unit_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("systemd/user"))
}

/// Quotes a path for `ExecStart=` if it needs it.
fn quote(p: &Path) -> String {
    let s = p.display().to_string();
    if s.chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\\')
    {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s
    }
}

/// The service and timer unit files.
pub fn units(exe: &Path, workspace: &Path) -> (String, String) {
    let service = format!(
        "[Unit]\nDescription=handforge: process weekly releases and notifications\nDocumentation=https://github.com/armansarvardin/handforge\n\n[Service]\nType=oneshot\nExecStart={} tick --workspace {}\n",
        quote(exe),
        quote(workspace)
    );
    let timer = format!(
        "[Unit]\nDescription=Run handforge tick every hour\nDocumentation=https://github.com/armansarvardin/handforge\n\n[Timer]\nOnCalendar=hourly\nPersistent=true\nOnStartupSec=2min\nUnit={SERVICE}\n\n[Install]\nWantedBy=timers.target\n"
    );
    (service, timer)
}

/// Runs `systemctl --user <args>`; `None` if systemctl cannot be started.
pub fn systemctl(args: &[&str]) -> Option<Output> {
    let program = std::env::var("HANDFORGE_SYSTEMCTL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "systemctl".to_string());
    Command::new(program)
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_files() {
        let (service, timer) = units(
            Path::new("/usr/bin/handforge"),
            Path::new("/home/alice/my handforge"),
        );
        insta::assert_snapshot!("service", service);
        insta::assert_snapshot!("timer", timer);
    }
}
