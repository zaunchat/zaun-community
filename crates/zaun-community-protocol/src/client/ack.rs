//! Ack cadence (§10.5): every 16 frames received, or 15 s after the first frame not yet
//! acked; separately, every 8 signal-only frames.

/// Counts received frame messages since the last `sync.ack`.
///
/// SPEC: §10.5 says "every 16 frames received", and the host's window counts SMP messages.
/// So every frame message counts, each fragment of a fragmented frame included, as the
/// window does: responses too ("responses are covered by the next ack"). The 15 s run from
/// the first frame not yet acked, so a lost tail is repaired within 15 s. Not counted as
/// frames: the answers to the client's own acks (counting them would make an idle session
/// ack every 15 s forever) and frames of `signal.*` events only, which never consume the
/// window. Those count on their own: the host sends at most 8 of them per ack (§10.5), so
/// the 8th makes an ack due, or signals would stop.
#[derive(Debug, Clone, Copy)]
pub(super) struct AckClock {
    frames: u32,
    signals: u32,
    since_ms: Option<u64>,
    every_frames: u32,
    every_signals: u32,
    every_ms: u64,
}

impl AckClock {
    pub(super) const fn new(every_frames: u32, every_signals: u32, every_ms: u64) -> Self {
        Self {
            frames: 0,
            signals: 0,
            since_ms: None,
            every_frames,
            every_signals,
            every_ms,
        }
    }

    /// Records one received frame at `now_ms`.
    pub(super) fn frame(&mut self, now_ms: u64) {
        self.frames = self.frames.saturating_add(1);
        self.since_ms.get_or_insert(now_ms);
    }

    /// Records one received frame that carries only signal events.
    pub(super) const fn signal(&mut self) {
        self.signals = self.signals.saturating_add(1);
    }

    /// Whether an ack is due at `now_ms`.
    pub(super) fn due(&self, now_ms: u64) -> bool {
        let frames = self.since_ms.is_some_and(|since| {
            self.frames >= self.every_frames || now_ms.saturating_sub(since) >= self.every_ms
        });
        frames || (self.every_signals > 0 && self.signals >= self.every_signals)
    }

    /// An ack was sent.
    pub(super) const fn reset(&mut self) {
        self.frames = 0;
        self.signals = 0;
        self.since_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::AckClock;

    #[test]
    fn sixteen_frames_or_fifteen_seconds_after_the_first_make_an_ack_due() {
        let mut clock = AckClock::new(16, 8, 15_000);
        assert!(!clock.due(0));
        clock.frame(1_000);
        for _ in 0..14 {
            clock.frame(2_000);
        }
        assert!(!clock.due(2_000), "15 frames are not enough");
        assert!(!clock.due(15_999));
        assert!(clock.due(16_000), "15 s after the first unacked frame");
        clock.frame(2_000);
        assert!(clock.due(2_000), "the 16th frame");
        clock.reset();
        assert!(!clock.due(100_000));
    }

    #[test]
    fn eight_signal_only_frames_make_an_ack_due_on_their_own() {
        let mut clock = AckClock::new(16, 8, 15_000);
        for _ in 0..7 {
            clock.signal();
        }
        assert!(!clock.due(1_000_000), "signals start no timer");
        clock.signal();
        assert!(clock.due(0));
        clock.reset();
        assert!(!clock.due(0));
    }
}
