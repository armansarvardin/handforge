//! The `handforge` command-line tool.

use clap::Parser;

/// One hand-written systems challenge every week.
#[derive(Debug, Parser)]
#[command(name = "handforge", version, about, long_about = None)]
struct Cli {}

fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    Ok(())
}
