//! Turning values back into JSON text.

use crate::value::Value;

/// How to lay out the output. Milestone 6 adds more choices.
#[derive(Debug, Clone, Copy)]
pub enum Layout {
    /// No whitespace at all, as with `-c`.
    Compact,
    /// One element or member per line, this many spaces per level.
    Indented(usize),
}

/// Formats one output value, without the trailing newline.
pub fn render(value: &Value, layout: Layout) -> String {
    todo!("milestone 1")
}
