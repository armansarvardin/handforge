//! `handforge check [--milestone <id> | --all] [--challenge <id>] [--json]`:
//! build the local working tree and run milestone checks through the
//! harness. First local passes are recorded once; regressions only warn.
//! Local results never complete a challenge.

use std::collections::BTreeSet;
use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_content::load::LoadedChallenge;
use handforge_core::events::{EventKind, PassSource};
use handforge_harness::{
    ChallengeTarget, CheckReport, CheckRequest, HarnessError, MilestoneRole,
    install_interrupt_handler, run_checks,
};

use crate::cli::{CheckArgs, Global};
use crate::content::Content;
use crate::exit::{refused, usage};
use crate::git;
use crate::session::{Session, StartedChallenge};

/// Exit code after Ctrl-C, like a shell.
pub const INTERRUPTED: u8 = 130;

pub fn run(g: &Global, a: CheckArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let started = s.started_challenge(a.challenge.as_deref())?;
    let progress = s.progress();
    let cp = progress
        .get(&started.id)
        .context("started challenge has progress")?;
    let ch = installed(&s.content, &started.id)?;
    let passed: BTreeSet<String> = cp
        .local_passes
        .union(&cp.verified_passes)
        .cloned()
        .collect();
    let (targets, regression) = select(ch, &passed, a.milestone.as_deref(), a.all)?;

    let mut req = request(&s, ch, &started, targets);
    req.target.regression = regression;
    let report = match execute(&req)? {
        Some(r) => r,
        None => return Ok(ExitCode::from(INTERRUPTED)),
    };
    if a.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.text());
    }

    // Record first local passes. Performance milestones also need `bench`.
    let mut recorded = Vec::new();
    for m in report
        .milestones
        .iter()
        .filter(|m| m.role != MilestoneRole::ArcRegression && m.passed)
        .filter(|m| !cp.local_passes.contains(&m.milestone))
    {
        let performance = ch
            .manifest
            .milestones
            .iter()
            .any(|ms| ms.id == m.milestone && ms.performance);
        if performance {
            eprintln!(
                "note: `{}` is a performance milestone; its checks pass, and `handforge bench` records the pass once its thresholds are met",
                m.milestone
            );
        } else if !recorded.contains(&m.milestone) {
            recorded.push(m.milestone.clone());
        }
    }
    let all_core = ch
        .manifest
        .core_milestones()
        .all(|m| passed.contains(&m.id) || recorded.contains(&m.id));
    let version = s.content.version.clone();
    s.append(
        recorded
            .iter()
            .map(|m| EventKind::MilestonePassed {
                challenge: started.id.clone(),
                milestone: m.clone(),
                content_version: version.clone(),
                source: PassSource::Local,
            })
            .collect(),
    )?;
    for m in &recorded {
        eprintln!("recorded: `{m}` passes locally");
        if s.ws.config.git.auto_commit {
            match git::auto_commit(&started.dir, &started.id, m) {
                Ok(true) => eprintln!(
                    "committed: {} (not pushed)",
                    git::auto_commit_message(&started.id, m)
                ),
                Ok(false) => {}
                Err(e) => eprintln!("warning: auto-commit failed: {}", e.0),
            }
        }
    }
    // The text report already warns about regressions; JSON readers get it on stderr.
    for m in report
        .milestones
        .iter()
        .filter(|m| a.json && m.role == MilestoneRole::Regression && !m.passed)
    {
        eprintln!(
            "warning: regression in `{}`: it passed before and fails now; the recorded pass is kept",
            m.milestone
        );
    }
    if report.passed() && all_core && !a.json {
        println!(
            "\nEvery core milestone passes locally. Local checks never complete a challenge: push your work and run `handforge submit` to evaluate the public repository."
        );
    }
    Ok(if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(crate::exit::FAILED)
    })
}

pub fn installed<'a>(content: &'a Content, id: &str) -> Result<&'a LoadedChallenge> {
    content.get(id).ok_or_else(|| {
        refused(format!(
            "`{id}` is not in the installed content; run `handforge update`"
        ))
    })
}

/// The milestones to run and the passed milestones to run again:
/// `--milestone` runs one, `--all` runs every milestone, and the default is
/// the first core milestone not passed yet (then the first stretch one),
/// followed by every passed milestone as a regression check.
fn select(
    ch: &LoadedChallenge,
    passed: &BTreeSet<String>,
    milestone: Option<&str>,
    all: bool,
) -> Result<(Vec<String>, Vec<String>)> {
    let ms = &ch.manifest.milestones;
    if let Some(m) = milestone {
        if !ms.iter().any(|x| x.id == m) {
            let ids: Vec<&str> = ms.iter().map(|m| m.id.as_str()).collect();
            return Err(usage(format!(
                "`{}` has no milestone `{m}`; its milestones are {}",
                ch.manifest.id,
                ids.join(", ")
            )));
        }
        return Ok((vec![m.to_string()], vec![]));
    }
    if all {
        return Ok((ms.iter().map(|m| m.id.clone()).collect(), vec![]));
    }
    let next = ms
        .iter()
        .find(|m| m.core && !passed.contains(&m.id))
        .or_else(|| ms.iter().find(|m| !passed.contains(&m.id)));
    let targets: Vec<String> = next.map(|m| m.id.clone()).into_iter().collect();
    let regression = ms
        .iter()
        .filter(|m| passed.contains(&m.id) && !targets.contains(&m.id))
        .map(|m| m.id.clone())
        .collect();
    Ok((targets, regression))
}

/// A check request for a challenge's working tree (or an extracted commit),
/// with the core milestones of earlier arc parts as arc regressions.
pub fn request(
    s: &Session,
    ch: &LoadedChallenge,
    started: &StartedChallenge,
    targets: Vec<String>,
) -> CheckRequest {
    let target = ChallengeTarget::new(&ch.dir, ch.manifest.clone(), targets);
    let mut req = CheckRequest::new(&started.dir, target, &started.language);
    req.arc_parts = arc_parts(&s.content, ch);
    req.challenges_root = Some(s.ws.challenges_dir());
    req
}

fn arc_parts(content: &Content, ch: &LoadedChallenge) -> Vec<ChallengeTarget> {
    let Some(arc) = &ch.manifest.arc else {
        return vec![];
    };
    content
        .track
        .arc_parts(&arc.id)
        .into_iter()
        .filter(|p| p.manifest.arc.as_ref().is_some_and(|a| a.part < arc.part))
        .map(|p| ChallengeTarget::core_milestones(&p.dir, p.manifest.clone()))
        .collect()
}

/// Runs the checks with build output on stderr. `Ok(None)` means the run was
/// interrupted (and cleaned up). Content errors are explained as such.
pub fn execute(req: &CheckRequest) -> Result<Option<CheckReport>> {
    // A second registration fails harmlessly; Ctrl-C is then handled already.
    let _ = install_interrupt_handler();
    let mut err = std::io::stderr();
    match run_checks(req, &mut err) {
        Ok(r) => Ok(Some(r)),
        Err(HarnessError::Interrupted) => {
            eprintln!("interrupted: stopped every process and removed the temporary directories");
            Ok(None)
        }
        Err(e @ HarnessError::Dsl(_)) => Err(refused(format!(
            "content error: {e}. This is a problem with the challenge, not your code; run `handforge update`, or report it with `handforge report`"
        ))),
        Err(e @ HarnessError::UnknownLanguage { .. }) => Err(refused(e.to_string())),
        Err(e) => Err(anyhow::Error::new(e)),
    }
}
