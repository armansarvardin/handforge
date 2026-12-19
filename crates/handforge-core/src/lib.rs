//! The handforge domain model, with no I/O.
//!
//! - [`model`] — `track.toml`, `topics.toml` and `challenge.toml`
//! - [`config`] — `handforge.toml`
//! - [`events`] — the versioned progress event schema and JSONL codec
//! - [`time`] — the clock port and weekly release slots
//! - [`release`] — the release engine (a pure fold over slots)
//! - [`progress`] — derived per-challenge progress and statistics
//! - [`leitner`] — the spaced-repetition scheduler
//! - [`ports`] — traits implemented by the CLI's adapters

pub mod config;
pub mod events;
pub mod leitner;
pub mod model;
pub mod notify;
pub mod ports;
pub mod progress;
pub mod release;
pub mod repo;
pub mod time;
