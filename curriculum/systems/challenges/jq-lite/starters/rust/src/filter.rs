//! The filter language: parsing it, then running it on one input.

use crate::position::PosError;
use crate::value::Value;

/// A parsed filter. `.` alone is enough for milestones 1 and 2; add a
/// variant per construct from milestone 3 on.
#[derive(Debug, Clone)]
pub enum Filter {
    Identity,
}

/// Parses filter text, reporting the first syntax error with its position.
pub fn parse(source: &str) -> Result<Filter, PosError> {
    todo!("milestone 3")
}

/// Runs a filter on one input. A filter produces zero or more outputs; the
/// `Err` is a runtime error message such as `Cannot iterate over null`.
pub fn run(filter: &Filter, input: &Value) -> Result<Vec<Value>, String> {
    todo!("milestone 3")
}
