//! Counters of the engine's per-connection work since it opened, for benchmarks and for the
//! tests that keep that work proportional to what changed, not to the number of connections.

/// Per-connection work done, counted since the engine opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Work {
    /// Connections a pass looked at after an input or tick (touched, or due for timers).
    pub visits: u64,
    /// Connection queues a pass tried to flush.
    pub flushes: u64,
    /// `events` batches built, sent or not (one that did not fit the window is put back).
    pub batches: u64,
    /// Connections whose timers ran in a tick.
    pub timers: u64,
}
