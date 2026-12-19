//! Error types.

use std::fmt;
use std::io;

/// A problem in a check or bench file, with the file and (when known) the line.
///
/// Displays as `checks/m2.toml:14: unknown field `stdot`` so authors can jump
/// straight to the problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslError {
    /// The file as given to the parser, e.g. `checks/m2.toml`.
    pub path: String,
    /// The 1-based line, when the problem can be located.
    pub line: Option<usize>,
    pub message: String,
}

impl DslError {
    pub(crate) fn new(path: &str, line: Option<usize>, message: impl Into<String>) -> Self {
        DslError {
            path: path.to_string(),
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for DslError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{}: {}", self.path, line, self.message),
            None => write!(f, "{}: {}", self.path, self.message),
        }
    }
}

impl std::error::Error for DslError {}

/// Everything that stops the harness from producing a report.
///
/// Learner mistakes (a failing build, a policy violation, a failing case) are
/// not errors: they are part of the report. These are content bugs, bad
/// requests from the caller, I/O problems and interruption.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    #[error(transparent)]
    Dsl(#[from] DslError),
    #[error(
        "challenge {challenge} has no build and run commands for language {language:?} (available: {available})"
    )]
    UnknownLanguage {
        challenge: String,
        language: String,
        available: String,
    },
    #[error("challenge {challenge} has no milestone {milestone:?}")]
    UnknownMilestone {
        challenge: String,
        milestone: String,
    },
    #[error("challenge {challenge} declares no bench file")]
    NoBench { challenge: String },
    #[error("bench file {path} has no workload {workload:?}")]
    UnknownWorkload { path: String, workload: String },
    #[error("bench.scale must be a positive number, got {0}")]
    InvalidScale(f64),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
    #[error("interrupted")]
    Interrupted,
    #[error("could not install the Ctrl-C handler: {0}")]
    Signal(String),
}

impl HarnessError {
    pub(crate) fn io(context: impl Into<String>, source: io::Error) -> Self {
        HarnessError::Io {
            context: context.into(),
            source,
        }
    }
}
