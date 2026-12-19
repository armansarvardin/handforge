//! ULID event ids and learner ids.
//!
//! Event ids take their time component from the real system clock even when
//! `HANDFORGE_NOW` pins event timestamps, so events written by successive
//! commands at the same pinned time still replay in the order they were written.

use ulid::{Generator, Ulid};

/// Generates strictly increasing ULIDs within one process.
#[derive(Debug, Default)]
pub struct IdGen(Generator);

impl IdGen {
    pub fn new() -> IdGen {
        IdGen(Generator::new())
    }

    pub fn next_id(&mut self) -> String {
        match self.0.generate() {
            Ok(u) => u.to_string(),
            Err(overflow) => overflow.commit_overflow_increment().to_string(),
        }
    }
}

/// A new stable learner id, `lrn_<ULID>`.
pub fn learner_id() -> String {
    format!("lrn_{}", Ulid::generate())
}
