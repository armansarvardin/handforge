//! {{title}}
//!
//! Usage: `{{challenge}} [-c] [filter]`, reading JSON values from stdin.
//!
//! Exit status: 0 on success, 2 for a usage error or malformed input,
//! 3 for a filter that does not parse, 5 when any input hit a runtime error.
//! See brief.md for the full requirements and guide.md for the milestones.

mod filter;
mod json;
mod position;
mod print;
mod value;

/// Command-line options. Add fields as the milestones need them.
#[derive(Debug, Default)]
pub struct Options {
    pub compact: bool,
    pub filter: Option<String>,
}

/// Parses the arguments after the program name.
pub fn parse_args(args: &[String]) -> Result<Options, String> {
    todo!("milestone 1: options first, then an optional filter")
}

fn main() {
    todo!("read stdin, parse values one by one, run the filter, print each result")
}
