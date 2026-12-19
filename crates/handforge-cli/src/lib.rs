//! The `handforge` command-line tool: adapters for the core ports (files,
//! git, the system clock) and the commands.
//!
//! Exit codes: 0 for success, 1 for a failed check, lint error or refusal,
//! 2 for a usage or configuration error.

pub mod author;
pub mod cli;
pub mod clock;
pub mod commands;
pub mod content;
pub mod docs;
pub mod exit;
pub mod gh;
pub mod git;
pub mod guard;
pub mod ids;
pub mod issues;
pub mod marker;
pub mod notifier;
pub mod prompt;
pub mod releases;
pub mod remote;
pub mod session;
pub mod store;
pub mod systemd;
pub mod workspace;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command, StatusArgs};
use crate::exit::Failure;

/// Parses the command line, runs the command and maps errors to exit codes.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let g = cli.global;
    let result = match cli.command {
        None => commands::status::run(&g, StatusArgs { json: false }),
        Some(Command::Init(a)) => commands::init::run(&g, a),
        Some(Command::Status(a)) => commands::status::run(&g, a),
        Some(Command::Start(a)) => commands::start::run(&g, a),
        Some(Command::Next(a)) => commands::schedule::next(&g, a),
        Some(Command::Skip(a)) => commands::schedule::skip(&g, a),
        Some(Command::Unskip(a)) => commands::schedule::unskip(&g, a),
        Some(Command::Pause(a)) => commands::schedule::pause(&g, a),
        Some(Command::Resume) => commands::schedule::resume(&g),
        Some(Command::Update(a)) => commands::update::run(&g, a),
        Some(Command::Open(a)) => commands::open::run(&g, a),
        Some(Command::Repo(c)) => commands::repo::run(&g, c),
        Some(Command::Check(a)) => commands::check::run(&g, a),
        Some(Command::Bench(a)) => commands::bench::run(&g, a),
        Some(Command::Submit(a)) => commands::submit::run(&g, a),
        Some(Command::Complete(a)) => commands::complete::run(&g, a),
        Some(Command::Verify(a)) => commands::submit::verify(&g, a),
        Some(Command::Hint(a)) => commands::hint::run(&g, a),
        Some(Command::Roadmap(a)) => commands::roadmap::run(&g, a),
        Some(Command::Stats(a)) => commands::stats::run(&g, a),
        Some(Command::Quiz(a)) => commands::quiz::run(&g, a),
        Some(Command::Export(a)) => commands::export::run(&g, a),
        Some(Command::Tick) => commands::tick::run(&g),
        Some(Command::Notify(c)) => commands::notify::run(&g, c),
        Some(Command::Report(a)) => commands::report::run(&g, a),
        Some(Command::Guard(cmd)) => commands::guard::run(&g, cmd),
        Some(Command::Doctor) => commands::doctor::run(&g),
        Some(Command::Author(cmd)) => author::run(cmd),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            let code = match e.downcast_ref::<Failure>() {
                Some(f) => f.code(),
                None => exit::FAILED,
            };
            eprintln!("error: {e:#}");
            ExitCode::from(code)
        }
    }
}
