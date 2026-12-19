//! Reading a stream of JSON values from raw bytes.

use crate::position::PosError;
use crate::value::Value;

/// Parses whitespace-separated JSON values one at a time. The input is raw
/// bytes, because decoding (and rejecting) UTF-8 is part of the job.
pub struct JsonStream<'a> {
    input: &'a [u8],
    // Add the state you need: where you are, in bytes and as line and column.
}

impl<'a> JsonStream<'a> {
    pub fn new(input: &'a [u8]) -> JsonStream<'a> {
        todo!("milestone 1")
    }

    /// The next value, `Ok(None)` at the end of the input, or the first error.
    pub fn next_value(&mut self) -> Result<Option<Value>, PosError> {
        todo!("milestone 1")
    }
}

#[cfg(test)]
mod tests {
    // Milestone 1 is a good place to start writing unit tests: one per
    // grammar rule, and one per error position in milestone 2.
}
