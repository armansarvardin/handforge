//! The starter-negative gate: built from the unmodified starter, every core
//! milestone must fail at least one check. A milestone whose checks all pass
//! against the starter doesn't verify anything.

use std::io::Write;

use anyhow::Result;
use handforge_content::load::LoadedChallenge;
use handforge_harness::{
    ChallengeTarget, CheckReport, CheckRequest, MilestoneRole, RunStatus, run_checks,
};
use serde::Serialize;

use crate::exit::refused;

#[derive(Debug, Default, Serialize)]
pub struct StarterRun {
    pub challenge: String,
    pub language: String,
    pub core_milestones: u32,
    /// Core milestones whose checks all pass against the starter.
    pub vacuous: Vec<String>,
    pub problems: Vec<String>,
    #[serde(skip)]
    pub report: Option<CheckReport>,
}

impl StarterRun {
    pub fn summary(&self) -> String {
        if !self.problems.is_empty() {
            return format!("{}: {}", self.language, self.problems.join("; "));
        }
        format!(
            "{}: {}/{} core milestones fail against the unmodified starter",
            self.language,
            self.core_milestones - self.vacuous.len() as u32,
            self.core_milestones
        )
    }
}

/// Copies the `language` starter to a temporary directory (as `start` would),
/// builds it, and runs the core milestones.
pub fn run_starter(
    ch: &LoadedChallenge,
    language: &str,
    out: &mut dyn Write,
) -> Result<StarterRun> {
    let m = &ch.manifest;
    let core: Vec<String> = m.core_milestones().map(|x| x.id.clone()).collect();
    let mut run = StarterRun {
        challenge: m.id.clone(),
        language: language.to_string(),
        core_milestones: core.len() as u32,
        ..StarterRun::default()
    };
    let starter = ch.dir.join("starters").join(language);
    if !starter.is_dir() {
        run.problems
            .push(format!("there is no starters/{language}/ template"));
        return Ok(run);
    }
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join(&m.id);
    std::fs::create_dir_all(&dir)?;
    crate::commands::start::copy_starter(&starter, &dir, &m.id, &m.title)?;
    let target = ChallengeTarget::new(&ch.dir, m.clone(), core);
    let req = CheckRequest::new(&dir, target, language);
    let report =
        run_checks(&req, out).map_err(|e| refused(format!("content error in `{}`: {e}", m.id)))?;
    match report.status {
        RunStatus::BuildFailed => run.problems.push("the starter does not build".to_string()),
        RunStatus::PolicyViolation => run
            .problems
            .push("the starter violates its own dependency policy".to_string()),
        RunStatus::Pass | RunStatus::Fail => {
            for ms in &report.milestones {
                if ms.role == MilestoneRole::Target
                    && ms.core
                    && ms.cases_total > 0
                    && ms.cases_passed == ms.cases_total
                {
                    run.vacuous.push(ms.milestone.clone());
                }
            }
        }
    }
    run.report = Some(report);
    Ok(run)
}
