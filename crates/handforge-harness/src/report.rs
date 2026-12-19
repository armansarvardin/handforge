//! Results and failure reports, with a human text rendering and `serde` JSON.
//!
//! Reports describe *what* was expected and *what* happened. They never
//! contain solution code: the expected values come from the check files.

use std::collections::BTreeMap;
use std::io::{self, Write};

use handforge_core::events::{MilestoneOutcome, Verdict};
use serde::Serialize;

use crate::build::{BuildOutcome, BuildStatus};
use crate::policy::PolicyReport;
use crate::text::{human_ms, quoted};

/// Pass or fail. Serialized as `"pass"` / `"fail"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseStatus {
    Pass,
    Fail,
}

/// The result of one check case.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CaseResult {
    pub id: String,
    pub status: CaseStatus,
    pub duration_ms: u64,
    /// What the case verifies (shown on failure).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explains: Option<String>,
    /// The guide section to reread, e.g. `guide.md#milestone-2-errors`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
    /// What was sent to the program. Present on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<CaseInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// Numbers reported by probes (for example `rps`, `p99_ms`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metrics: BTreeMap<String, f64>,
}

impl CaseResult {
    pub fn passed(&self) -> bool {
        self.status == CaseStatus::Pass
    }
}

/// The input of a case, as written in the check file (placeholders such as
/// `{port}` are shown unsubstituted so the report is reproducible).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CaseInput {
    /// The command line: the program and its arguments.
    pub command: String,
    /// For server cases: `server` (the command above starts the server).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// One line per step, nested steps indented.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<String>,
}

/// What kind of failure a case had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// Output, status, headers or files differ from the expectation.
    Mismatch,
    /// The program or an exchange took longer than the case allows.
    Timeout,
    /// The server did not accept connections in time.
    ServerNotListening,
    /// The server exited before or during the case.
    ServerExited,
    /// A connection could not be made or broke.
    Connection,
    /// The program spoke something that is not the expected protocol.
    Protocol,
    /// A probe's assertion failed.
    Probe,
    /// The harness could not set the case up (for example a missing fixture).
    Setup,
}

/// Why a case failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub kind: FailureKind,
    /// A one-line summary.
    pub message: String,
    /// The step that failed, e.g. `step 3: expect_http c1 status 404`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// The request or data sent just before the failure (truncated).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mismatches: Vec<Mismatch>,
    /// Extra lines of explanation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The tail of the program's (or server's) stderr.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
}

impl Failure {
    pub(crate) fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Failure {
            kind,
            message: message.into(),
            step: None,
            request: None,
            mismatches: Vec::new(),
            notes: Vec::new(),
            stderr: None,
        }
    }

    pub(crate) fn from_mismatches(mismatches: Vec<Mismatch>) -> Self {
        let mut message = mismatches
            .first()
            .map(Mismatch::summary)
            .unwrap_or_else(|| "mismatch".to_string());
        if mismatches.len() > 1 {
            message.push_str(&format!(" (and {} more)", mismatches.len() - 1));
        }
        Failure {
            mismatches,
            ..Failure::new(FailureKind::Mismatch, message)
        }
    }

    pub(crate) fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

/// One expectation that did not hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mismatch {
    /// What was compared: `stdout`, `exit code`, `HTTP status`, `header content-type`, `file out.txt`, …
    pub subject: String,
    /// How: `exact`, `lines`, `lines (unordered)`, `regex`, `json`, `bytes`, or `equal` for scalars.
    pub matcher: String,
    /// The expectation (truncated).
    pub expected: String,
    /// What the program produced (truncated).
    pub actual: String,
    /// A unified diff of expected and actual, for multi-line values (truncated).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Mismatch {
    pub(crate) fn scalar(
        subject: impl Into<String>,
        expected: impl ToString,
        actual: impl ToString,
    ) -> Self {
        Mismatch {
            subject: subject.into(),
            matcher: "equal".to_string(),
            expected: expected.to_string(),
            actual: actual.to_string(),
            diff: None,
            note: None,
        }
    }

    fn is_scalar(&self) -> bool {
        self.matcher == "equal"
    }

    fn single_line(&self) -> bool {
        let short = |s: &str| !s.contains('\n') && s.chars().count() <= 80;
        short(&self.expected) && short(&self.actual)
    }

    /// A one-line summary such as `HTTP status: expected 404, got 500`.
    pub fn summary(&self) -> String {
        if self.is_scalar() {
            format!(
                "{}: expected {}, got {}",
                self.subject, self.expected, self.actual
            )
        } else if self.single_line() && self.matcher != "regex" {
            format!(
                "{} ({}): expected {}, got {}",
                self.subject,
                self.matcher,
                quoted(self.expected.as_bytes(), 80),
                quoted(self.actual.as_bytes(), 80)
            )
        } else {
            format!("{} does not match ({})", self.subject, self.matcher)
        }
    }
}

/// Why a milestone was run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneRole {
    /// A milestone the learner is working on.
    Target,
    /// A milestone that passed before, run again to catch regressions.
    Regression,
    /// A core milestone of an earlier part of the same arc.
    ArcRegression,
}

/// The results of one milestone's check file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MilestoneReport {
    /// The challenge the milestone belongs to (differs from the report's for arc regressions).
    pub challenge: String,
    pub milestone: String,
    pub title: String,
    pub core: bool,
    pub role: MilestoneRole,
    pub passed: bool,
    pub cases_passed: u32,
    pub cases_total: u32,
    pub duration_ms: u64,
    pub cases: Vec<CaseResult>,
}

impl MilestoneReport {
    /// The progress-log form of this result.
    pub fn outcome(&self) -> MilestoneOutcome {
        MilestoneOutcome {
            milestone: self.milestone.clone(),
            core: self.core,
            passed: self.passed,
            cases_passed: self.cases_passed,
            cases_total: self.cases_total,
        }
    }

    /// `m3: Title`, `m1: Title (regression)` or, for arcs, `m1: Title` under
    /// a `regression: <challenge>` group heading (see [`CheckReport::render_text`]).
    pub fn heading(&self) -> String {
        match self.role {
            MilestoneRole::Target | MilestoneRole::ArcRegression => {
                format!("{}: {}", self.milestone, self.title)
            }
            MilestoneRole::Regression => format!("{}: {} (regression)", self.milestone, self.title),
        }
    }
}

/// The overall result of a check run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// Every selected case passed.
    Pass,
    /// At least one case failed.
    Fail,
    /// The build failed or timed out; no checks ran.
    BuildFailed,
    /// The dependency policy was violated; no checks ran.
    PolicyViolation,
}

/// Everything `run_checks` found out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckReport {
    pub challenge: String,
    pub language: String,
    pub status: RunStatus,
    /// `None` when the run stopped at the dependency policy before building.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildOutcome>,
    pub policy: PolicyReport,
    pub milestones: Vec<MilestoneReport>,
    pub duration_ms: u64,
}

impl CheckReport {
    /// `true` only when every selected case passed (the CLI exits zero).
    pub fn passed(&self) -> bool {
        self.status == RunStatus::Pass
    }

    /// Milestone outcomes of the checked challenge itself (targets and
    /// regressions, not arc parts), in run order.
    pub fn milestone_outcomes(&self) -> Vec<MilestoneOutcome> {
        self.milestones
            .iter()
            .filter(|m| m.role != MilestoneRole::ArcRegression)
            .map(MilestoneReport::outcome)
            .collect()
    }

    /// Outcomes of earlier arc parts, as `(challenge id, outcome)`.
    pub fn arc_outcomes(&self) -> Vec<(String, MilestoneOutcome)> {
        self.milestones
            .iter()
            .filter(|m| m.role == MilestoneRole::ArcRegression)
            .map(|m| (m.challenge.clone(), m.outcome()))
            .collect()
    }

    /// The evaluation verdict: build and policy first, then `Pass` when every
    /// core milestone that ran (including arc regressions) passed.
    pub fn verdict(&self) -> Verdict {
        match self.status {
            RunStatus::BuildFailed => Verdict::BuildFailed,
            RunStatus::PolicyViolation => Verdict::PolicyViolation,
            RunStatus::Pass | RunStatus::Fail => {
                let core: Vec<_> = self.milestones.iter().filter(|m| m.core).collect();
                if !core.is_empty() && core.iter().all(|m| m.passed) {
                    Verdict::Pass
                } else {
                    Verdict::Incomplete
                }
            }
        }
    }

    /// All cases that failed, with their milestone.
    pub fn failures(&self) -> impl Iterator<Item = (&MilestoneReport, &CaseResult)> {
        self.milestones
            .iter()
            .flat_map(|m| m.cases.iter().filter(|c| !c.passed()).map(move |c| (m, c)))
    }

    /// Pretty JSON (the `--json` output).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("reports always serialize")
    }

    /// The human rendering: build line, policy violations, then one block per
    /// milestone with a failure report for each failed case. Earlier arc parts
    /// are grouped under `regression: <challenge>`.
    pub fn render_text(&self, w: &mut dyn Write) -> io::Result<()> {
        if let Some(build) = &self.build {
            render_build_line(build, w)?;
        }
        render_policy(&self.policy, w)?;
        let mut arc_group: Option<&str> = None;
        for m in &self.milestones {
            writeln!(w)?;
            let indent = if m.role == MilestoneRole::ArcRegression {
                if arc_group != Some(m.challenge.as_str()) {
                    writeln!(w, "regression: {}", m.challenge)?;
                    arc_group = Some(m.challenge.as_str());
                }
                "  "
            } else {
                arc_group = None;
                ""
            };
            writeln!(w, "{indent}{}", m.heading())?;
            for case in &m.cases {
                render_case(case, &format!("{indent}  "), w)?;
            }
            writeln!(
                w,
                "{indent}  {}/{} cases passed{}",
                m.cases_passed,
                m.cases_total,
                if m.passed {
                    ""
                } else {
                    " — milestone not passed"
                }
            )?;
            if !m.passed && m.role != MilestoneRole::Target {
                writeln!(
                    w,
                    "{indent}  warning: regression in {} — it passed before and now fails",
                    m.milestone
                )?;
            }
        }
        if !self.milestones.is_empty() {
            let total: u32 = self.milestones.iter().map(|m| m.cases_total).sum();
            let passed: u32 = self.milestones.iter().map(|m| m.cases_passed).sum();
            writeln!(w)?;
            writeln!(
                w,
                "{}: {passed}/{total} cases passed",
                if self.passed() { "PASS" } else { "FAIL" }
            )?;
        }
        Ok(())
    }

    /// The text rendering as a `String`.
    pub fn text(&self) -> String {
        let mut buf = Vec::new();
        self.render_text(&mut buf)
            .expect("writing to a Vec cannot fail");
        String::from_utf8_lossy(&buf).into_owned()
    }
}

pub(crate) fn render_build_line(build: &BuildOutcome, w: &mut dyn Write) -> io::Result<()> {
    match build.status {
        BuildStatus::Ok => writeln!(
            w,
            "build: ok ({}, {})",
            build.command,
            human_ms(build.duration_ms)
        ),
        BuildStatus::Failed | BuildStatus::TimedOut | BuildStatus::Error => {
            writeln!(w, "build: FAILED — {}", build.message)?;
            writeln!(w, "  command: {}", build.command)?;
            writeln!(w, "  no checks were run")
        }
    }
}

fn render_policy(policy: &PolicyReport, w: &mut dyn Write) -> io::Result<()> {
    if let Some(err) = &policy.error {
        writeln!(
            w,
            "dependency policy: could not read the dependencies: {err}"
        )?;
    }
    if policy.violations.is_empty() {
        return Ok(());
    }
    writeln!(
        w,
        "dependency policy: {} violation{} — no checks were run",
        policy.violations.len(),
        if policy.violations.len() == 1 {
            ""
        } else {
            "s"
        }
    )?;
    for v in &policy.violations {
        writeln!(w, "  {} (in {}): {}", v.dependency, v.package, v.message)?;
    }
    if let Some(reason) = policy.violations.first().map(|v| &v.reason) {
        writeln!(w, "  why: {reason}")?;
    }
    Ok(())
}

pub(crate) fn render_case(case: &CaseResult, indent: &str, w: &mut dyn Write) -> io::Result<()> {
    let status = match case.status {
        CaseStatus::Pass => "PASS",
        CaseStatus::Fail => "FAIL",
    };
    writeln!(
        w,
        "{indent}{status} {} ({})",
        case.id,
        human_ms(case.duration_ms)
    )?;
    let Some(failure) = &case.failure else {
        return Ok(());
    };
    let i2 = format!("{indent}    ");
    if let Some(explains) = &case.explains {
        writeln!(w, "{i2}verifies: {explains}")?;
    }
    if let Some(input) = &case.input {
        render_input(input, &i2, w)?;
    }
    if let Some(step) = &failure.step {
        writeln!(w, "{i2}failed at {step}")?;
    }
    if let Some(request) = &failure.request {
        writeln!(w, "{i2}sent:")?;
        for line in request.trim_end().lines() {
            writeln!(w, "{i2}  {}", line.trim_end_matches('\r'))?;
        }
    }
    writeln!(w, "{i2}{}", failure.message)?;
    for m in &failure.mismatches {
        // A lone scalar mismatch is already the failure's message.
        if failure.mismatches.len() == 1 && m.is_scalar() && m.summary() == failure.message {
            continue;
        }
        render_mismatch(m, &i2, w)?;
    }
    for note in &failure.notes {
        writeln!(w, "{i2}note: {note}")?;
    }
    if let Some(stderr) = &failure.stderr {
        writeln!(w, "{i2}stderr:")?;
        for line in stderr.lines() {
            writeln!(w, "{i2}  {line}")?;
        }
    }
    if let Some(guide) = &case.guide {
        writeln!(w, "{i2}reread: {guide}")?;
    }
    Ok(())
}

fn render_input(input: &CaseInput, indent: &str, w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "{indent}input:")?;
    match input.mode.as_deref() {
        Some(mode) => writeln!(w, "{indent}  {mode}: {}", input.command)?,
        None => writeln!(w, "{indent}  command: {}", input.command)?,
    }
    if let Some(stdin) = &input.stdin {
        writeln!(w, "{indent}  stdin: {stdin}")?;
    }
    if !input.files.is_empty() {
        writeln!(w, "{indent}  files: {}", input.files.join(", "))?;
    }
    for (k, v) in &input.env {
        writeln!(w, "{indent}  env: {k}={v}")?;
    }
    if !input.steps.is_empty() {
        writeln!(w, "{indent}  steps:")?;
        for s in &input.steps {
            writeln!(w, "{indent}    {s}")?;
        }
    }
    if let Some(probe) = &input.probe {
        writeln!(w, "{indent}  probe: {probe}")?;
    }
    Ok(())
}

fn render_mismatch(m: &Mismatch, indent: &str, w: &mut dyn Write) -> io::Result<()> {
    if m.is_scalar() {
        writeln!(w, "{indent}- {}", m.summary())?;
    } else if let Some(diff) = &m.diff {
        writeln!(w, "{indent}- {} ({}) differs:", m.subject, m.matcher)?;
        for line in diff.lines() {
            writeln!(w, "{indent}    {line}")?;
        }
    } else if m.single_line() {
        writeln!(w, "{indent}- {} ({}):", m.subject, m.matcher)?;
        writeln!(
            w,
            "{indent}    expected: {}",
            quoted(m.expected.as_bytes(), 200)
        )?;
        writeln!(
            w,
            "{indent}    actual:   {}",
            quoted(m.actual.as_bytes(), 200)
        )?;
    } else {
        writeln!(w, "{indent}- {} ({}):", m.subject, m.matcher)?;
        writeln!(w, "{indent}    expected:")?;
        for line in m.expected.lines() {
            writeln!(w, "{indent}      {line}")?;
        }
        writeln!(w, "{indent}    actual:")?;
        for line in m.actual.lines() {
            writeln!(w, "{indent}      {line}")?;
        }
    }
    if let Some(note) = &m.note {
        writeln!(w, "{indent}    note: {note}")?;
    }
    Ok(())
}
