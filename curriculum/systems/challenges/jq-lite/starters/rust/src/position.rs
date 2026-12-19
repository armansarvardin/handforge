//! Positions and positioned errors, shared by the JSON parser and the filter parser.

/// A 1-based line and column; columns count characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// An error at a position. Its `Display` should end with
/// `at line <L>, column <C>`.
#[derive(Debug, Clone)]
pub struct PosError {
    pub message: String,
    pub at: Position,
}

impl std::fmt::Display for PosError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        todo!("milestone 2")
    }
}
