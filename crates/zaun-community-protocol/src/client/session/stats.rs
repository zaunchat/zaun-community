//! What a session sent on its own (resends, acks, resumes), for measuring sync traffic.

use super::Session;

/// Counts of the requests a [`Session`] made itself since it was created.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionStats {
    /// Commands sent again with the same `request_id` (§7.3).
    pub resends: u64,
    /// `sync.ack` requests sent (§10.5).
    pub acks: u64,
    /// `sync.resume` and catch-up `sync.events` requests sent (§10.3).
    pub resumes: u64,
    /// Gaps seen in a stream (§10).
    pub gaps: u64,
}

impl Session {
    /// What this session sent on its own so far.
    #[must_use]
    pub const fn stats(&self) -> SessionStats {
        self.stats
    }
}
