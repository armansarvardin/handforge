//! Exit codes and the error type that carries one.

use std::fmt;

/// A failed check, a lint error or a refusal.
pub const FAILED: u8 = 1;
/// A usage or configuration error.
pub const USAGE: u8 = 2;

/// An error with a specific exit code.
#[derive(Debug)]
pub enum Failure {
    /// Exit code 2: bad arguments, a missing track, an invalid config.
    Usage(String),
    /// Exit code 1: the command refused to act.
    Refused(String),
}

impl Failure {
    pub fn code(&self) -> u8 {
        match self {
            Failure::Usage(_) => USAGE,
            Failure::Refused(_) => FAILED,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Usage(m) | Failure::Refused(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Failure {}

/// Shorthand for a usage error.
pub fn usage(msg: impl Into<String>) -> anyhow::Error {
    Failure::Usage(msg.into()).into()
}

/// Shorthand for a refusal.
pub fn refused(msg: impl Into<String>) -> anyhow::Error {
    Failure::Refused(msg.into()).into()
}
