//! The handforge black-box check harness.
//!
//! The harness treats the learner's program as a black box: it builds it,
//! then talks to it only through arguments, stdin, stdout, stderr, exit
//! codes, files in a temporary directory, TCP and HTTP.
//!
//! - [`run_checks`] builds a source directory, enforces the dependency
//!   policy and runs milestone checks, regressions and arc regressions.
//!   `handforge check` passes the working tree; evaluation passes a clean
//!   `git archive` extraction.
//! - [`run_bench`] runs `bench.toml` workloads and compares them with
//!   thresholds scaled by `bench.scale`.
//! - [`parse_check_file`] / [`parse_bench_file`] parse the check DSL (see
//!   `docs/check-dsl.md`); content lint can use them to validate files.
//! - [`install_interrupt_handler`] (or [`interrupt`] from the caller's own
//!   handler) terminates every process the harness started on Ctrl-C.

/// The check-harness kinds this harness can run: `cli` cases and `tcp` and
/// `http` server steps. A manifest's `harness` list names the kinds it needs;
/// `handforge author capabilities` prints this list, and the authoring plan
/// stops at the first challenge that needs a kind missing from it.
pub const SUPPORTED_HARNESS_KINDS: &[&str] = &["cli", "tcp", "http"];

mod bench;
mod build;
pub mod dsl;
mod error;
mod exec;
mod matcher;
mod net;
mod policy;
mod probes;
mod process;
mod report;
mod run;
mod subst;
mod text;
mod upstream;

pub use bench::{
    BenchFile, BenchReport, BenchRequest, Bound, ThresholdCheck, Thresholds, Workload,
    WorkloadResult, evaluate_thresholds, load_bench_file, parse_bench_file, run_bench,
};
pub use build::{BUILD_OUTPUT_CAP, BuildOutcome, BuildStatus, Program, run_build};
pub use dsl::{CheckFile, load_check_file, parse_check_file};
pub use error::{DslError, HarnessError};
pub use matcher::{Matcher, json_eq};
pub use policy::{DepSource, PolicyReport, PolicyViolation, check_dependency_policy};
pub use probes::{PROBES, ProbeSpec};
pub use process::{
    KILL_GRACE, clear_interrupt, install_interrupt_handler, interrupt, is_interrupted,
    live_process_groups,
};
pub use report::{
    CaseInput, CaseResult, CaseStatus, CheckReport, Failure, FailureKind, MilestoneReport,
    MilestoneRole, Mismatch, RunStatus,
};
pub use run::{
    ChallengeTarget, CheckObserver, CheckRequest, DEFAULT_BUILD_TIMEOUT, MilestoneHeader,
    run_checks, run_checks_with,
};
