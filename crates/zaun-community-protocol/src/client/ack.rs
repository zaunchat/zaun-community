//! Ack cadence (§10.5): every 16 frames received, or 15 s after the first frame not yet
//! acked; separately, every 8 signal-only frames. With `ack.prompt` (§6.2), also every 4
//! messages of either kind, and 2 s after the first event frame, since the last ack or command.

/// The prompt cadence a session keeps once its welcome lists `ack.prompt` (§10.5): the host
/// then sends at most 8 messages past the member's last ack or command, and stops pushing to
/// a member whose ack is overdue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Prompt {
    /// Frame and signal-only messages together that make an ack due.
    pub messages: u32,
    /// How long after the first event frame not yet acked an ack is due.
    pub ms: u64,
}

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
///
/// The prompt cadence counts from the last ack or command, as the host does: a command tells
/// the host the member is there, and what it sent before the command arrived is owed no ack.
/// So a member that acts does not also ack. Its timer starts only at an event frame: a
/// response answers something the client just said.
#[derive(Debug, Clone, Copy)]
pub(super) struct AckClock {
    frames: u32,
    signals: u32,
    since_ms: Option<u64>,
    /// Messages since the last ack or command, frames and signals (the prompt cadence).
    owed: u32,
    /// The first event frame since the last ack or command (the prompt cadence's timer).
    event_ms: Option<u64>,
    every_frames: u32,
    every_signals: u32,
    every_ms: u64,
    prompt: Option<Prompt>,
}

impl AckClock {
    pub(super) const fn new(every_frames: u32, every_signals: u32, every_ms: u64) -> Self {
        Self {
            frames: 0,
            signals: 0,
            since_ms: None,
            owed: 0,
            event_ms: None,
            every_frames,
            every_signals,
            every_ms,
            prompt: None,
        }
    }

    /// Keeps the prompt cadence (the welcome listed `ack.prompt`), or not.
    pub(super) const fn set_prompt(&mut self, prompt: Option<Prompt>) {
        self.prompt = prompt;
    }

    /// Records one received frame message at `now_ms`.
    pub(super) fn frame(&mut self, now_ms: u64) {
        self.frames = self.frames.saturating_add(1);
        self.owed = self.owed.saturating_add(1);
        self.since_ms.get_or_insert(now_ms);
    }

    /// Records that a received whole frame carried events (not a response) at `now_ms`.
    pub(super) fn event(&mut self, now_ms: u64) {
        self.event_ms.get_or_insert(now_ms);
    }

    /// Records one received frame that carries only signal events.
    pub(super) const fn signal(&mut self) {
        self.signals = self.signals.saturating_add(1);
        self.owed = self.owed.saturating_add(1);
    }

    /// A command went (not a signal, not an ack): the host owes nothing it sent before.
    pub(super) const fn commanded(&mut self) {
        self.owed = 0;
        self.event_ms = None;
    }

    /// Whether an ack is due at `now_ms`.
    pub(super) fn due(&self, now_ms: u64) -> bool {
        let frames = self.since_ms.is_some_and(|since| {
            self.frames >= self.every_frames || now_ms.saturating_sub(since) >= self.every_ms
        });
        let signals = self.every_signals > 0 && self.signals >= self.every_signals;
        frames || signals || self.prompt_due(now_ms)
    }

    fn prompt_due(&self, now_ms: u64) -> bool {
        self.prompt.is_some_and(|p| {
            self.owed >= p.messages
                || self
                    .event_ms
                    .is_some_and(|at| now_ms.saturating_sub(at) >= p.ms)
        })
    }

    /// An ack was sent.
    pub(super) const fn reset(&mut self) {
        self.frames = 0;
        self.signals = 0;
        self.since_ms = None;
        self.owed = 0;
        self.event_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{AckClock, Prompt};

    const PROMPT: Prompt = Prompt {
        messages: 4,
        ms: 2_000,
    };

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

    #[test]
    fn a_prompt_session_acks_two_seconds_after_the_first_event_frame() {
        let mut clock = AckClock::new(16, 8, 15_000);
        clock.set_prompt(Some(PROMPT));
        clock.frame(1_000);
        clock.event(1_000);
        assert!(!clock.due(2_999));
        assert!(clock.due(3_000), "2 s after the first unacked event frame");
        clock.reset();
        assert!(!clock.due(10_000));
    }

    #[test]
    fn a_prompt_session_acks_every_four_messages_signals_included() {
        let mut clock = AckClock::new(16, 8, 15_000);
        clock.set_prompt(Some(PROMPT));
        clock.frame(0);
        clock.frame(0);
        clock.signal();
        assert!(!clock.due(0), "three messages are not enough");
        clock.signal();
        assert!(
            clock.due(0),
            "the host holds the next ones past 8: ack at 4"
        );
    }

    #[test]
    fn a_command_ends_what_the_prompt_cadence_owes_but_not_the_window() {
        let mut clock = AckClock::new(16, 8, 15_000);
        clock.set_prompt(Some(PROMPT));
        for _ in 0..3 {
            clock.frame(0);
            clock.event(0);
        }
        clock.commanded();
        clock.frame(0);
        assert!(!clock.due(2_000), "one message since the command, no timer");
        clock.event(2_000);
        assert!(clock.due(4_000));
        assert!(
            clock.due(15_000),
            "the window's 15 s still run from the first frame"
        );
    }

    #[test]
    fn a_response_alone_starts_no_prompt_timer() {
        let mut clock = AckClock::new(16, 8, 15_000);
        clock.set_prompt(Some(PROMPT));
        clock.frame(0);
        assert!(!clock.due(14_999), "answers wait for the usual cadence");
        assert!(clock.due(15_000));
    }

    #[test]
    fn without_the_capability_the_usual_cadence_holds() {
        let mut clock = AckClock::new(16, 8, 15_000);
        for _ in 0..4 {
            clock.frame(0);
            clock.event(0);
        }
        assert!(!clock.due(14_999));
    }
}
