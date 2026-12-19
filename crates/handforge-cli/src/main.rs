//! The `handforge` command-line tool.
//!
//! Exit codes: 0 for success, 1 for a failed check, lint error or refusal,
//! 2 for a usage or configuration error.

mod author;
mod cli;
mod exit;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command};
use crate::exit::Failure;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Author(cmd) => author::run(cmd),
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
