//! Command-line definitions.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// One hand-written systems challenge every week.
#[derive(Debug, Parser)]
#[command(name = "handforge", version, about, long_about = None, propagate_version = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Tools for curriculum authors.
    #[command(subcommand)]
    Author(AuthorCommand),
}

#[derive(Debug, Subcommand)]
pub enum AuthorCommand {
    /// Lint a track (or one challenge directory) and report every finding.
    Lint(LintArgs),
    /// Scaffold a draft challenge with every required file and heading.
    New(NewArgs),
}

#[derive(Debug, Args)]
pub struct LintArgs {
    /// Track directory (containing track.toml) or a challenge directory.
    /// Defaults to the current directory if it is a track, else curriculum/systems.
    pub path: Option<PathBuf>,
    /// Print findings as a JSON array on stdout.
    #[arg(long)]
    pub json: bool,
    /// Lint drafts as if they were ready.
    #[arg(long)]
    pub as_ready: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Kebab-case challenge id, such as `http-server`.
    pub id: String,
    /// Track directory. Defaults like `author lint`.
    #[arg(long)]
    pub track: Option<PathBuf>,
}
