//! Wall-clock measurement for the benchmark: the only place this crate reads real time.
//!
//! The engine itself runs on a [`ManualClock`](zaun_community_engine::clock::ManualClock) so
//! that protocol timers are deterministic; these readings measure how long the engine and the
//! simulated clients take on this machine, which is the point of a benchmark.

use std::time::Instant;

/// A started stopwatch.
#[derive(Debug, Clone, Copy)]
pub struct Stopwatch(Instant);

impl Stopwatch {
    /// Starts a stopwatch now.
    #[must_use]
    pub fn start() -> Self {
        // Benchmarks measure elapsed real time; `clippy.toml` bans `Instant::now` so that
        // protocol code reads time through a `Clock`, which does not apply to measurement.
        #[allow(clippy::disallowed_methods)]
        let now = Instant::now();
        Self(now)
    }

    /// Nanoseconds since [`Stopwatch::start`].
    #[must_use]
    pub fn ns(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}
