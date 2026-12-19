//! `next`, `skip`, `unskip`, `pause` and `resume`.

use std::process::ExitCode;

use anyhow::Result;
use handforge_core::release::{self, NextRelease, ReleaseError};
use handforge_core::time::WEEK;
use jiff::civil::{Date, DateTime, Time};

use crate::cli::{Global, NextArgs, PauseArgs, SkipArgs, UnskipArgs};
use crate::exit::{FAILED, refused, usage};
use crate::prompt;
use crate::session::Session;

fn refuse(e: ReleaseError) -> anyhow::Error {
    refused(e.to_string())
}

/// One line describing the next release.
pub fn describe_next(s: &Session) -> Result<String> {
    let cfg = s.release_config()?;
    let entries = s.entries();
    let st = s.state();
    Ok(match release::next_release(&cfg, &entries, &st, s.now) {
        NextRelease::At { at, challenge } => {
            format!(
                "next release: {} → {} (`{challenge}`)",
                s.format_local(at),
                s.content.title(&challenge)
            )
        }
        NextRelease::AfterEarly { at, challenge } => format!(
            "next release: {} → {} (`{challenge}`); the slot before it was used by an early unlock",
            s.format_local(at),
            s.content.title(&challenge)
        ),
        NextRelease::Held { reason, challenge } => match reason {
            handforge_core::events::HeldReason::AtLimit => format!(
                "next release: held; `{challenge}` unlocks as soon as you complete or skip an active challenge (limit {})",
                cfg.max_active
            ),
            handforge_core::events::HeldReason::ContentNotReady => format!(
                "next release: waiting for content; `{challenge}` is not ready in the installed content yet, run `handforge update`"
            ),
        },
        NextRelease::Paused { until: Some(u) } => {
            format!(
                "releases are paused until {}; `handforge resume` ends the pause early",
                s.format_local(u)
            )
        }
        NextRelease::Paused { until: None } => {
            "releases are paused until you run `handforge resume`".to_string()
        }
        NextRelease::TrackComplete => "track complete: nothing left to release".to_string(),
        NextRelease::Unknown => "no release history; run `handforge init`".to_string(),
    })
}

pub fn next(g: &Global, a: NextArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let cfg = s.release_config()?;
    let entries = s.entries();
    let st = s.state();
    if let Some(id) = a.bonus {
        let kinds = release::request_bonus(&cfg, &entries, &st, &id, s.now).map_err(refuse)?;
        s.append(kinds)?;
        println!(
            "unlocked bonus challenge {} (`{id}`). It counts toward your active limit and uses no release slot.",
            s.content.title(&id)
        );
        println!("run `handforge start {id}` to begin");
        return Ok(ExitCode::SUCCESS);
    }
    if !a.early {
        println!("{}", describe_next(&s)?);
        return Ok(ExitCode::SUCCESS);
    }
    let kinds = release::request_early(&cfg, &entries, &st, s.now).map_err(refuse)?;
    let id = kinds
        .iter()
        .find_map(|k| match k {
            handforge_core::events::EventKind::ChallengeUnlocked { challenge, .. } => {
                Some(challenge.clone())
            }
            _ => None,
        })
        .unwrap_or_default();
    let slot = match release::next_release(&cfg, &entries, &st, s.now) {
        NextRelease::At { at, .. } => Some(at),
        _ => None,
    };
    let question = match slot {
        Some(at) => format!(
            "Unlock `{id}` now? This uses up the release on {}.",
            s.format_local(at)
        ),
        None => format!("Unlock `{id}` now?"),
    };
    if !prompt::confirm(&question, a.yes)? {
        println!("nothing unlocked");
        return Ok(ExitCode::from(FAILED));
    }
    s.append(kinds)?;
    println!("unlocked {} (`{id}`) early", s.content.title(&id));
    if let Some(at) = slot {
        println!("the release on {} is used up", s.format_local(at));
    }
    println!("{}", describe_next(&s)?);
    println!("run `handforge start {id}` to begin");
    Ok(ExitCode::SUCCESS)
}

pub fn skip(g: &Global, a: SkipArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let st = s.state();
    let id = match a.id {
        Some(id) => id,
        None => {
            let active = st.active();
            match active.as_slice() {
                [one] => one.to_string(),
                [] => {
                    return Err(refused(
                        "no challenge is active, so there is nothing to skip",
                    ));
                }
                many => {
                    return Err(usage(format!(
                        "more than one challenge is active ({}); name the one to skip",
                        many.join(", ")
                    )));
                }
            }
        }
    };
    let kinds = release::skip(&st, &id).map_err(refuse)?;
    let question = match release::skip_needs_arc_warning(&s.entries(), &id) {
        Some(arc) => {
            eprintln!(
                "warning: `{id}` is part of the `{arc}` arc, and later `{arc}` parts build on this project."
            );
            format!("Skip `{id}` anyway?")
        }
        None => format!("Skip `{id}`? It will stop counting toward your active limit."),
    };
    if !prompt::confirm(&question, a.yes)? {
        println!("not skipped");
        return Ok(ExitCode::from(FAILED));
    }
    s.append(kinds)?;
    println!("skipped `{id}`; `handforge unskip {id}` makes it active again");
    // A held release may fire now that a slot is free.
    s.advance()?;
    println!("{}", describe_next(&s)?);
    for w in crate::issues::sync(&mut s) {
        eprintln!("warning: {w}");
    }
    Ok(ExitCode::SUCCESS)
}

pub fn unskip(g: &Global, a: UnskipArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let cfg = s.release_config()?;
    let kinds = release::unskip(&cfg, &s.state(), &a.id).map_err(refuse)?;
    s.append(kinds)?;
    println!("`{}` is active again", a.id);
    Ok(ExitCode::SUCCESS)
}

pub fn pause(g: &Global, a: PauseArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let until = match (a.weeks, a.until.as_deref()) {
        (Some(0), _) => return Err(usage("--weeks must be at least 1")),
        (Some(w), _) => Some(
            s.now
                .checked_add(WEEK * i32::try_from(w).map_err(|_| usage("--weeks is too large"))?)
                .map_err(|e| usage(e.to_string()))?,
        ),
        (None, Some(d)) => {
            let date: Date = d
                .parse()
                .map_err(|_| usage(format!("--until: invalid date `{d}`; use YYYY-MM-DD")))?;
            let tz =
                jiff::tz::TimeZone::get(&s.ws.config.timezone).map_err(|e| usage(e.to_string()))?;
            let t = tz
                .to_timestamp(DateTime::from_parts(date, Time::midnight()))
                .map_err(|e| usage(e.to_string()))?;
            if t <= s.now {
                return Err(usage(format!("--until {d} is not in the future")));
            }
            Some(t)
        }
        (None, None) => None,
    };
    let kinds = release::pause(&s.state(), s.now, until).map_err(refuse)?;
    s.append(kinds)?;
    match until {
        Some(u) => println!(
            "releases paused until {}; slots before then release nothing",
            s.format_local(u)
        ),
        None => println!("releases paused until you run `handforge resume`"),
    }
    println!("checks, hints and submissions keep working while paused");
    println!("{}", describe_next(&s)?);
    Ok(ExitCode::SUCCESS)
}

pub fn resume(g: &Global) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let kinds = release::resume(&s.state(), s.now).map_err(refuse)?;
    s.append(kinds)?;
    println!("releases resumed");
    s.advance()?;
    println!("{}", describe_next(&s)?);
    Ok(ExitCode::SUCCESS)
}
