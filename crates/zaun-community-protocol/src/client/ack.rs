//! Ack cadence (§10.5): at least every 8 frames received or every 30 s while frames arrive.

/// Counts received frames since the last `sync.ack`.
///
/// SPEC: §10.5 says "every 8 frames received". Responses count against the host's in-flight
/// window too ("responses are covered by the next ack"), so every received frame counts
/// (a batch is one frame) except the responses to the client's own acks: counting those
/// would make an idle session ack every 30 s forever.
#[derive(Debug, Clone, Copy)]
pub(super) struct AckClock {
    frames: u32,
    since_ms: Option<u64>,
    every_frames: u32,
    every_ms: u64,
}

impl AckClock {
    pub(super) const fn new(every_frames: u32, every_ms: u64) -> Self {
        Self {
            frames: 0,
            since_ms: None,
            every_frames,
            every_ms,
        }
    }

    /// Records one received frame at `now_ms`.
    pub(super) fn frame(&mut self, now_ms: u64) {
        self.frames = self.frames.saturating_add(1);
        self.since_ms.get_or_insert(now_ms);
    }

    /// Whether an ack is due at `now_ms`.
    pub(super) fn due(&self, now_ms: u64) -> bool {
        match self.since_ms {
            None => false,
            Some(since) => {
                self.frames >= self.every_frames || now_ms.saturating_sub(since) >= self.every_ms
            }
        }
    }

    /// An ack was sent.
    pub(super) fn reset(&mut self) {
        self.frames = 0;
        self.since_ms = None;
    }
}
