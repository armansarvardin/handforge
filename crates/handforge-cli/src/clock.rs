//! The system clock adapter, with the `HANDFORGE_NOW` debugging override.

use anyhow::Result;
use handforge_core::time::parse_now_override;
use jiff::Timestamp;

use crate::exit::usage;

/// The environment variable that pins "now" (RFC 3339). A debugging aid and
/// test hook only.
pub const NOW_ENV: &str = "HANDFORGE_NOW";

/// The current instant: `HANDFORGE_NOW` when set, else the system time.
pub fn now() -> Result<Timestamp> {
    let value = std::env::var(NOW_ENV).ok();
    match parse_now_override(value.as_deref()) {
        Ok(Some(t)) => Ok(t),
        Ok(None) => Ok(Timestamp::now()),
        Err(e) => Err(usage(format!("{NOW_ENV}: {e}"))),
    }
}
