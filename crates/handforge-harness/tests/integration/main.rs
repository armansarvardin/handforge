//! Integration tests of the harness against the toy programs in
//! `tests/fixtures/` (harness fixtures, not challenge solutions).
//!
//! The Ctrl-C test lives in `tests/interrupt.rs` because interrupting is
//! process-wide and would disturb the tests running here in parallel.

mod bench;
mod build;
mod cli;
mod common;
mod policy;
mod probes;
mod reports;
mod run;
mod server;
mod supervision;
