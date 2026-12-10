//! The time seam: the one sanctioned `Instant::now` and `SystemTime::now` of this crate.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// The current monotonic instant.
#[must_use]
pub(crate) fn now() -> Instant {
    // `clippy.toml` bans `Instant::now` elsewhere so time is read in one place. The runtime
    // needs real elapsed time for CPU deadlines, timers, auto-defer and crash windows.
    #[allow(clippy::disallowed_methods)]
    let now = Instant::now();
    now
}

/// Milliseconds since the Unix epoch, for what outlives the process (storage expiry).
#[must_use]
pub(crate) fn epoch_ms() -> u64 {
    // As above: the one wall-clock read of this crate.
    #[allow(clippy::disallowed_methods)]
    let now = SystemTime::now();
    now.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
