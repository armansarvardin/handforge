//! The library entry point (task 7.9): milestone selection, regressions,
//! arc regressions, content errors and progress callbacks.

use handforge_core::events::Verdict;
use handforge_harness::{
    BuildOutcome, CaseResult, ChallengeTarget, CheckObserver, CheckRequest, HarnessError,
    MilestoneHeader, MilestoneRole, RunStatus, run_checks, run_checks_with,
};

use crate::common::{Content, manifest};

const PASSING: &str =
    "[[case]]\nid = \"echo\"\nargs = [\"echo-args\", \"ok\"]\nexpect = { stdout = \"ok\\n\" }\n";
const FAILING: &str = "[[case]]\nid = \"echo\"\nexplains = \"Arguments come back.\"\nargs = [\"echo-args\", \"ok\"]\nexpect = { stdout = \"no\\n\" }\n";

fn three_milestones(m1: &str) -> Content {
    let c = Content::new();
    c.check("m1", m1).check("m2", PASSING).check("m3", PASSING);
    c
}

/// Spec: Check command — default milestone selection. `m3` runs first,
/// then `m1` and `m2` as regressions, grouped by milestone.
#[test]
fn target_then_regressions_grouped_by_milestone() {
    let c = three_milestones(PASSING);
    let m = manifest(
        "toy",
        "toy-cli",
        &[("m1", true), ("m2", true), ("m3", true)],
    );
    let mut target = ChallengeTarget::new(c.path(), m, vec!["m3".into()]);
    target.regression = vec!["m1".into(), "m2".into()];
    let report = run_checks(
        &CheckRequest::new(c.path(), target, "rust"),
        &mut std::io::sink(),
    )
    .unwrap();
    let order: Vec<(&str, MilestoneRole)> = report
        .milestones
        .iter()
        .map(|m| (m.milestone.as_str(), m.role))
        .collect();
    assert_eq!(
        order,
        vec![
            ("m3", MilestoneRole::Target),
            ("m1", MilestoneRole::Regression),
            ("m2", MilestoneRole::Regression)
        ]
    );
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(report.verdict(), Verdict::Pass);
    let text = report.text();
    let pos = |s: &str| {
        text.find(s)
            .unwrap_or_else(|| panic!("{s:?} not in\n{text}"))
    };
    assert!(pos("m3: Milestone 3") < pos("m1: Milestone 1 (regression)"));
    assert!(pos("m1: Milestone 1 (regression)") < pos("m2: Milestone 2 (regression)"));
    assert!(text.ends_with("PASS: 3/3 cases passed\n"), "{text}");
    let outcomes = report.milestone_outcomes();
    assert_eq!(outcomes.len(), 3);
    assert!(
        outcomes
            .iter()
            .all(|o| o.passed && o.core && o.cases_total == 1)
    );
}

/// Spec: Milestone results recorded — regression. A failing earlier
/// milestone is a warning; its outcome says it failed (the CLI keeps the
/// recorded pass).
#[test]
fn failing_regression_is_reported_as_a_regression() {
    let c = three_milestones(FAILING);
    let m = manifest(
        "toy",
        "toy-cli",
        &[("m1", true), ("m2", true), ("m3", true)],
    );
    let mut target = ChallengeTarget::new(c.path(), m, vec!["m3".into()]);
    target.regression = vec!["m1".into(), "m2".into()];
    let report = run_checks(
        &CheckRequest::new(c.path(), target, "rust"),
        &mut std::io::sink(),
    )
    .unwrap();
    assert_eq!(report.status, RunStatus::Fail);
    let m1 = report
        .milestones
        .iter()
        .find(|m| m.milestone == "m1")
        .unwrap();
    assert_eq!(m1.role, MilestoneRole::Regression);
    assert!(!m1.passed);
    assert!(!m1.outcome().passed);
    let m3 = report
        .milestones
        .iter()
        .find(|m| m.milestone == "m3")
        .unwrap();
    assert!(m3.passed);
    let text = report.text();
    assert!(text.contains("warning: regression in m1"), "{text}");
    assert_eq!(report.failures().count(), 1);
}

/// Spec: Arc regression — part two breaks part one.
#[test]
fn arc_part_failures_are_grouped_under_the_earlier_challenge() {
    let part1 = Content::new();
    part1.check("m1", FAILING).check("m2", PASSING);
    let part2 = Content::new();
    part2.check("m1", PASSING);
    let target = ChallengeTarget::new(
        part2.path(),
        manifest("redis-data-persistence", "toy-cli", &[("m1", true)]),
        vec!["m1".into()],
    );
    let arc = ChallengeTarget::core_milestones(
        part1.path(),
        manifest("redis-protocol", "toy-cli", &[("m1", true), ("m2", true)]),
    );
    let mut req = CheckRequest::new(part2.path(), target, "rust");
    req.arc_parts = vec![arc];
    let report = run_checks(&req, &mut std::io::sink()).unwrap();
    let roles: Vec<(&str, &str, MilestoneRole)> = report
        .milestones
        .iter()
        .map(|m| (m.challenge.as_str(), m.milestone.as_str(), m.role))
        .collect();
    assert_eq!(
        roles,
        vec![
            ("redis-data-persistence", "m1", MilestoneRole::Target),
            ("redis-protocol", "m1", MilestoneRole::ArcRegression),
            ("redis-protocol", "m2", MilestoneRole::ArcRegression),
        ]
    );
    let text = report.text();
    let heading = text
        .find("\nregression: redis-protocol\n")
        .unwrap_or_else(|| panic!("{text}"));
    let failure = text
        .find("  m1: Milestone 1\n    FAIL echo")
        .unwrap_or_else(|| panic!("{text}"));
    assert!(heading < failure, "{text}");
    assert_eq!(
        report.milestone_outcomes().len(),
        1,
        "arc parts are not this challenge's milestones"
    );
    let arcs = report.arc_outcomes();
    assert_eq!(arcs.len(), 2);
    assert_eq!(arcs[0].0, "redis-protocol");
    assert!(!arcs[0].1.passed);
    assert_eq!(report.verdict(), Verdict::Incomplete);
}

#[test]
fn content_errors_unknown_milestones_and_languages_are_errors() {
    let c = Content::new();
    c.check(
        "m1",
        "[[case]]\nid = \"a\"\nargs = []\nexpect = { stdout = { exact = \"x\", regex = \"y\" } }\n",
    );
    let src = tempfile::tempdir().unwrap();
    let mut m = manifest("toy", "toy-cli", &[("m1", true)]);
    m.languages.get_mut("rust").unwrap().build = "touch built".into();
    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m.clone(), vec!["m1".into()]),
        "rust",
    );
    match run_checks(&req, &mut std::io::sink()) {
        Err(HarnessError::Dsl(e)) => {
            assert_eq!(e.path, "checks/m1.toml");
            assert_eq!(e.line, Some(4));
            assert!(e.to_string().starts_with("checks/m1.toml:4: "), "{e}");
        }
        other => panic!("expected a DSL error, got {other:?}"),
    }
    assert!(
        !src.path().join("built").exists(),
        "content errors are found before building"
    );

    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m.clone(), vec!["m9".into()]),
        "rust",
    );
    assert!(
        matches!(run_checks(&req, &mut std::io::sink()), Err(HarnessError::UnknownMilestone { milestone, .. }) if milestone == "m9")
    );

    let req = CheckRequest::new(
        src.path(),
        ChallengeTarget::new(c.path(), m, vec!["m1".into()]),
        "typescript",
    );
    let err = run_checks(&req, &mut std::io::sink()).unwrap_err();
    assert!(err.to_string().contains("typescript"), "{err}");
    assert!(matches!(err, HarnessError::UnknownLanguage { .. }));
}

#[derive(Default)]
struct Log(Vec<String>);

impl CheckObserver for Log {
    fn build_started(&mut self, command: &str) {
        self.0.push(format!("build {command}"));
    }
    fn build_finished(&mut self, build: &BuildOutcome) {
        self.0.push(format!("built {}", build.ok()));
    }
    fn milestone_started(&mut self, m: &MilestoneHeader) {
        self.0.push(format!("milestone {}", m.milestone));
    }
    fn case_finished(&mut self, m: &MilestoneHeader, case: &CaseResult) {
        self.0.push(format!(
            "case {}/{} {}",
            m.milestone,
            case.id,
            case.passed()
        ));
    }
}

#[test]
fn observer_sees_progress_in_order() {
    let c = three_milestones(FAILING);
    let m = manifest(
        "toy",
        "toy-cli",
        &[("m1", true), ("m2", true), ("m3", true)],
    );
    let target = ChallengeTarget::all_milestones(c.path(), m);
    let mut log = Log::default();
    let report = run_checks_with(
        &CheckRequest::new(c.path(), target, "rust"),
        &mut std::io::sink(),
        &mut log,
    )
    .unwrap();
    assert_eq!(report.milestones.len(), 3);
    assert_eq!(
        log.0,
        vec![
            "build true",
            "built true",
            "milestone m1",
            "case m1/echo false",
            "milestone m2",
            "case m2/echo true",
            "milestone m3",
            "case m3/echo true"
        ]
    );
}
