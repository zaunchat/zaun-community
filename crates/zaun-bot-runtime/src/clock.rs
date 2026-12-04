//! The monotonic time seam: the one sanctioned `Instant::now` of this crate.

use std::time::Instant;

/// The current monotonic instant.
#[must_use]
pub(crate) fn now() -> Instant {
    // `clippy.toml` bans `Instant::now` elsewhere so time is read in one place. The runtime
    // needs real elapsed time for CPU deadlines, timers, auto-defer and crash windows.
    #[allow(clippy::disallowed_methods)]
    let now = Instant::now();
    now
}
