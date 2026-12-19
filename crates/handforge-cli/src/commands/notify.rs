//! `handforge notify install|uninstall|status|test`: the systemd user timer
//! that runs `handforge tick` hourly, and a test of every enabled channel.

use std::fs;
use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_core::notify;

use crate::cli::{Global, NotifyCommand};
use crate::exit::refused;
use crate::gh::{self, Auth};
use crate::session::Session;
use crate::systemd::{self, SERVICE, TIMER};

pub fn run(g: &Global, cmd: NotifyCommand) -> Result<ExitCode> {
    match cmd {
        NotifyCommand::Install => install(g),
        NotifyCommand::Uninstall => uninstall(),
        NotifyCommand::Status => status(g),
        NotifyCommand::Test => test(g),
    }
}

fn systemctl_ok(args: &[&str]) -> Result<()> {
    match systemd::systemctl(args) {
        Some(o) if o.status.success() => Ok(()),
        Some(o) => Err(refused(format!(
            "`systemctl --user {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        ))),
        None => Err(refused(
            "`systemctl` is not available: the timer needs systemd. Run `handforge tick` hourly from cron or launchd instead",
        )),
    }
}

fn install(g: &Global) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let dir = systemd::unit_dir().context("cannot find the systemd user unit directory")?;
    let exe = std::env::current_exe().context("cannot find the handforge executable")?;
    let (service, timer) = systemd::units(&exe, &s.ws.root);
    fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    fs::write(dir.join(SERVICE), service)?;
    fs::write(dir.join(TIMER), timer)?;
    systemctl_ok(&["daemon-reload"])?;
    systemctl_ok(&["enable", "--now", TIMER])?;
    println!(
        "installed and enabled {TIMER}: `handforge tick` runs every hour for {}",
        s.ws.root.display()
    );
    println!("units: {}", dir.display());
    println!(
        "`handforge notify status` shows the next run; `handforge notify test` sends a sample"
    );
    Ok(ExitCode::SUCCESS)
}

fn uninstall() -> Result<ExitCode> {
    let dir = systemd::unit_dir().context("cannot find the systemd user unit directory")?;
    let installed = dir.join(TIMER).exists() || dir.join(SERVICE).exists();
    if !installed {
        println!("the handforge timer is not installed");
        return Ok(ExitCode::SUCCESS);
    }
    // Disabling fails harmlessly if the timer was never enabled.
    let _ = systemd::systemctl(&["disable", "--now", TIMER]);
    for unit in [TIMER, SERVICE] {
        let p = dir.join(unit);
        if p.exists() {
            fs::remove_file(&p).with_context(|| format!("cannot remove {}", p.display()))?;
        }
    }
    let _ = systemd::systemctl(&["daemon-reload"]);
    println!(
        "disabled {TIMER} and removed its unit files from {}",
        dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// `KEY=value` lines of `systemctl show`.
fn show(unit: &str, props: &[&str]) -> Vec<(String, String)> {
    let mut args = vec!["show", unit];
    for p in props {
        args.extend(["--property", p]);
    }
    systemd::systemctl(&args)
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_string(), v.trim().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn status(g: &Global) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let dir = systemd::unit_dir().context("cannot find the systemd user unit directory")?;
    let installed = dir.join(TIMER).exists() && dir.join(SERVICE).exists();
    if installed {
        let props = show(
            TIMER,
            &["ActiveState", "UnitFileState", "NextElapseUSecRealtime"],
        );
        let get = |k: &str| {
            props
                .iter()
                .find(|(p, _)| p == k)
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
        };
        println!(
            "timer      {TIMER} installed · {} · {}",
            get("ActiveState").unwrap_or("state unknown"),
            get("UnitFileState").unwrap_or("enablement unknown")
        );
        if let Some(next) = get("NextElapseUSecRealtime") {
            println!("next run   {next}");
        }
        println!("units      {}", dir.display());
    } else {
        println!("timer      not installed: `handforge notify install` sets it up");
    }
    let last = fs::read_to_string(s.ws.root.join(".handforge/cache/last-tick"))
        .ok()
        .and_then(|t| t.trim().parse::<jiff::Timestamp>().ok());
    match last {
        Some(t) => println!("last tick  {}", s.format_local(t)),
        None => println!("last tick  never"),
    }
    let n = &s.ws.config.notify;
    println!(
        "channels   desktop {} · GitHub issues {}",
        if n.desktop { "on" } else { "off" },
        if n.github_issues { "on" } else { "off" }
    );
    Ok(ExitCode::SUCCESS)
}

fn test(g: &Global) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let n = &s.ws.config.notify;
    let mut failed = false;
    let mut any = false;
    if n.desktop {
        any = true;
        match crate::notifier::from_env().notify(&notify::sample()) {
            Ok(()) => println!("desktop: ok, a sample notification was sent"),
            Err(e) => {
                failed = true;
                println!("desktop: failed: {e}");
            }
        }
    }
    if n.github_issues {
        any = true;
        // Checked without creating an issue: an issue is a public post.
        match (crate::issues::repository(&s), gh::auth()) {
            (None, _) => {
                failed = true;
                println!(
                    "github: failed: no repository; set `notify.issues_repo` or add a GitHub `origin` to the workspace"
                );
            }
            (Some(_), Auth::Missing) => {
                failed = true;
                println!("github: failed: the GitHub CLI `gh` is not installed");
            }
            (Some(_), Auth::NotLoggedIn) => {
                failed = true;
                println!("github: failed: `gh` is not logged in; run `gh auth login`");
            }
            (Some(repo), Auth::Ok) => {
                match gh::run(&["repo", "view", &repo, "--json", "nameWithOwner"]) {
                    Some(o) if o.status.success() => println!(
                        "github: ok, release issues go to {repo} (no test issue was created)"
                    ),
                    _ => {
                        failed = true;
                        println!("github: failed: cannot access {repo} with `gh`");
                    }
                }
            }
        }
    }
    if !any {
        println!("no notification channel is enabled (`notify.desktop`, `notify.github_issues`)");
    }
    Ok(if failed {
        ExitCode::from(crate::exit::FAILED)
    } else {
        ExitCode::SUCCESS
    })
}
