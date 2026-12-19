//! The library entry point: build, enforce the dependency policy, and run
//! milestone checks (plus regressions and arc regressions) against a source
//! directory. `handforge check` passes the working tree; evaluation passes a
//! clean `git archive` extraction. Nothing here assumes a `.git` directory.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use handforge_core::model::ChallengeManifest;

use crate::build::{BuildOutcome, BuildStatus, Program, run_build};
use crate::dsl::{CheckFile, load_check_file};
use crate::error::HarnessError;
use crate::exec::{RunEnv, run_case};
use crate::policy::{PolicyReport, check_dependency_policy};
use crate::report::{CaseResult, CheckReport, MilestoneReport, MilestoneRole, RunStatus};

/// The default build time limit for local checks.
pub const DEFAULT_BUILD_TIMEOUT: Duration = Duration::from_secs(600);

/// A challenge whose milestones should run.
#[derive(Debug, Clone)]
pub struct ChallengeTarget {
    /// The challenge's content directory (with `checks/`, `fixtures/`, `bench.toml`).
    pub content_dir: PathBuf,
    pub manifest: ChallengeManifest,
    /// Milestones to run, in order, reported with [`MilestoneRole::Target`].
    pub milestones: Vec<String>,
    /// Milestones that passed earlier, run after the targets with
    /// [`MilestoneRole::Regression`].
    pub regression: Vec<String>,
}

impl ChallengeTarget {
    /// A target that runs the given milestones.
    pub fn new(
        content_dir: impl Into<PathBuf>,
        manifest: ChallengeManifest,
        milestones: Vec<String>,
    ) -> Self {
        ChallengeTarget {
            content_dir: content_dir.into(),
            manifest,
            milestones,
            regression: Vec::new(),
        }
    }

    /// A target that runs every milestone (core and stretch), as evaluation does.
    pub fn all_milestones(content_dir: impl Into<PathBuf>, manifest: ChallengeManifest) -> Self {
        let ms = manifest.milestones.iter().map(|m| m.id.clone()).collect();
        ChallengeTarget::new(content_dir, manifest, ms)
    }

    /// A target that runs the core milestones (for arc regression).
    pub fn core_milestones(content_dir: impl Into<PathBuf>, manifest: ChallengeManifest) -> Self {
        let ms = manifest.core_milestones().map(|m| m.id.clone()).collect();
        ChallengeTarget::new(content_dir, manifest, ms)
    }
}

/// Everything [`run_checks`] needs.
#[derive(Debug, Clone)]
pub struct CheckRequest {
    /// The directory to build and run: a working tree or an extracted archive.
    pub source_dir: PathBuf,
    /// The challenge being checked. Its `languages.<language>` entry supplies
    /// the build and run commands and the dependency policy.
    pub target: ChallengeTarget,
    /// Earlier parts of the same arc. Their milestones run against the same
    /// program, reported with [`MilestoneRole::ArcRegression`].
    pub arc_parts: Vec<ChallengeTarget>,
    /// The key in `manifest.languages`, e.g. `rust`.
    pub language: String,
    pub build_timeout: Duration,
    /// The workspace's `challenges/` directory: path dependencies into it are
    /// always allowed by the dependency policy.
    pub challenges_root: Option<PathBuf>,
}

impl CheckRequest {
    pub fn new(
        source_dir: impl Into<PathBuf>,
        target: ChallengeTarget,
        language: impl Into<String>,
    ) -> Self {
        CheckRequest {
            source_dir: source_dir.into(),
            target,
            arc_parts: Vec::new(),
            language: language.into(),
            build_timeout: DEFAULT_BUILD_TIMEOUT,
            challenges_root: None,
        }
    }
}

/// Identifies a milestone while it runs (for [`CheckObserver`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneHeader {
    pub challenge: String,
    pub milestone: String,
    pub title: String,
    pub core: bool,
    pub role: MilestoneRole,
}

/// Live progress callbacks, for a CLI that prints results as they come.
pub trait CheckObserver {
    fn build_started(&mut self, _command: &str) {}
    fn build_finished(&mut self, _build: &BuildOutcome) {}
    fn milestone_started(&mut self, _milestone: &MilestoneHeader) {}
    fn case_finished(&mut self, _milestone: &MilestoneHeader, _case: &CaseResult) {}
}

struct NoObserver;
impl CheckObserver for NoObserver {}

/// Builds the solution, checks the dependency policy and runs the selected
/// milestones. Build output streams to `out`.
///
/// Order: load and validate every selected check file (content errors are
/// `Err`), check the dependency policy (violations stop the run before
/// building), build (failure or timeout stops the run), then run each
/// milestone's cases: targets, then regressions, then arc parts.
///
/// Returns `Err` for content errors, unknown languages or milestones, and
/// interruption ([`HarnessError::Interrupted`], after cleaning up).
pub fn run_checks(req: &CheckRequest, out: &mut dyn Write) -> Result<CheckReport, HarnessError> {
    run_checks_with(req, out, &mut NoObserver)
}

/// [`run_checks`] with live progress callbacks.
pub fn run_checks_with(
    req: &CheckRequest,
    out: &mut dyn Write,
    observer: &mut dyn CheckObserver,
) -> Result<CheckReport, HarnessError> {
    let started = Instant::now();
    let manifest = &req.target.manifest;
    let spec =
        manifest
            .languages
            .get(&req.language)
            .ok_or_else(|| HarnessError::UnknownLanguage {
                challenge: manifest.id.clone(),
                language: req.language.clone(),
                available: manifest
                    .languages
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
            })?;

    // 1. Load every check file first: content errors are not the learner's.
    let mut plan: Vec<(MilestoneHeader, CheckFile, PathBuf)> = Vec::new();
    let mut add =
        |t: &ChallengeTarget, ids: &[String], role: MilestoneRole| -> Result<(), HarnessError> {
            for id in ids {
                let m = t
                    .manifest
                    .milestone(id)
                    .ok_or_else(|| HarnessError::UnknownMilestone {
                        challenge: t.manifest.id.clone(),
                        milestone: id.clone(),
                    })?;
                let file = load_check_file(&t.content_dir, &m.checks)?;
                let header = MilestoneHeader {
                    challenge: t.manifest.id.clone(),
                    milestone: m.id.clone(),
                    title: m.title.clone(),
                    core: m.core,
                    role,
                };
                plan.push((header, file, absolute(&t.content_dir.join("fixtures"))));
            }
            Ok(())
        };
    add(&req.target, &req.target.milestones, MilestoneRole::Target)?;
    add(
        &req.target,
        &req.target.regression,
        MilestoneRole::Regression,
    )?;
    for part in &req.arc_parts {
        add(part, &part.milestones, MilestoneRole::ArcRegression)?;
    }

    let mut report = CheckReport {
        challenge: manifest.id.clone(),
        language: req.language.clone(),
        status: RunStatus::Fail,
        build: None,
        policy: PolicyReport::default(),
        milestones: Vec::new(),
        duration_ms: 0,
    };
    let finish = |mut r: CheckReport, status: RunStatus| {
        r.status = status;
        r.duration_ms = started.elapsed().as_millis() as u64;
        Ok(r)
    };

    // 2. Dependency policy.
    if let Some(policy) = &spec.deps {
        report.policy = check_dependency_policy(
            &req.source_dir,
            &req.language,
            policy,
            req.challenges_root.as_deref(),
        );
        if !report.policy.violations.is_empty() {
            return finish(report, RunStatus::PolicyViolation);
        }
    }

    // 3. Build.
    observer.build_started(&spec.build);
    let mut build = run_build(&spec.build, &req.source_dir, req.build_timeout, out)?;
    let program = match Program::resolve(spec, &manifest.id, &req.source_dir) {
        Ok(p) => Some(p),
        Err(e) => {
            if build.ok() {
                build.status = BuildStatus::Failed;
                build.message = e;
            }
            None
        }
    };
    if let Some(p) = &program
        && build.ok()
        && p.missing()
    {
        build.status = BuildStatus::Failed;
        build.message = format!(
            "the build succeeded but {} does not exist; check the package or binary name (the run command is {:?})",
            p.display, spec.run
        );
    }
    observer.build_finished(&build);
    let build_ok = build.ok();
    report.build = Some(build);
    if !build_ok {
        return finish(report, RunStatus::BuildFailed);
    }
    if report.policy.error.is_some() {
        return finish(report, RunStatus::PolicyViolation);
    }
    let program = program.expect("resolved when the build is ok");

    // 4. Cases.
    for (header, file, fixtures) in plan {
        observer.milestone_started(&header);
        let env = RunEnv {
            program: &program,
            fixtures,
        };
        let m_started = Instant::now();
        let mut cases = Vec::with_capacity(file.cases.len());
        for case in &file.cases {
            let result = run_case(case, &file.upstreams, &env)?;
            observer.case_finished(&header, &result);
            cases.push(result);
        }
        let passed_n = cases.iter().filter(|c| c.passed()).count() as u32;
        let total = cases.len() as u32;
        report.milestones.push(MilestoneReport {
            challenge: header.challenge,
            milestone: header.milestone,
            title: header.title,
            core: header.core,
            role: header.role,
            passed: total > 0 && passed_n == total,
            cases_passed: passed_n,
            cases_total: total,
            duration_ms: m_started.elapsed().as_millis() as u64,
            cases,
        });
    }
    let all = report.milestones.iter().all(|m| m.passed);
    finish(
        report,
        if all {
            RunStatus::Pass
        } else {
            RunStatus::Fail
        },
    )
}

pub(crate) fn absolute(p: &Path) -> PathBuf {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}
