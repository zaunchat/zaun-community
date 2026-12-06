//! Whether a stay is stranded: every participant it reached is unreachable now.
//!
//! A TURN server that restarts forgets the allocation without a word; the client only learns
//! at the next refresh, up to half an hour later (it asks for 30 minutes). Meanwhile each
//! connection's ICE checks go unanswered and it drops to `Disconnected`. When every
//! connection that was up is down for a while and none is up, the relay (or this side's
//! network) is the likely cause, and the stay ends so the application can join again.
//!
//! Only connections that were up count: a newcomer still connecting, or a peer that never
//! answers, never strands a stay; neither does an empty channel.

use std::time::{Duration, Instant};

/// The watch over a stay's connections; off unless the application asked for it.
#[derive(Debug)]
pub(super) struct Stranded {
    after: Option<Duration>,
    /// Since when no connection has been up while one that was up exists.
    since: Option<Instant>,
}

impl Stranded {
    pub(super) const fn new(after: Option<Duration>) -> Self {
        Self { after, since: None }
    }

    /// `up` connections are up now and `were_up` more were up once and are down; whether the
    /// stay has been stranded long enough to end.
    pub(super) fn check(&mut self, up: usize, were_up: usize, t: Instant) -> bool {
        let Some(after) = self.after else {
            return false;
        };
        if up > 0 || were_up == 0 {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(t);
        t.saturating_duration_since(since) >= after
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER: Duration = Duration::from_secs(20);

    fn at(base: Instant, secs: u64) -> Instant {
        base + Duration::from_secs(secs)
    }

    #[test]
    fn off_by_default() {
        let base = crate::media::input::now();
        let mut s = Stranded::new(None);
        assert!(!s.check(0, 3, base));
        assert!(!s.check(0, 3, at(base, 3_600)));
    }

    #[test]
    fn ends_once_every_reached_peer_is_down_long_enough() {
        let base = crate::media::input::now();
        let mut s = Stranded::new(Some(AFTER));
        assert!(!s.check(0, 2, base));
        assert!(!s.check(0, 2, at(base, 19)));
        assert!(s.check(0, 2, at(base, 20)));
    }

    #[test]
    fn one_connection_up_resets_the_wait() {
        let base = crate::media::input::now();
        let mut s = Stranded::new(Some(AFTER));
        assert!(!s.check(0, 1, base));
        assert!(!s.check(1, 0, at(base, 15)));
        assert!(!s.check(0, 1, at(base, 16)));
        assert!(!s.check(0, 1, at(base, 35)));
        assert!(s.check(0, 1, at(base, 36)));
    }

    #[test]
    fn peers_never_reached_or_an_empty_channel_never_strand() {
        let base = crate::media::input::now();
        let mut s = Stranded::new(Some(AFTER));
        // A newcomer still connecting, or nobody left in the channel.
        assert!(!s.check(0, 0, base));
        assert!(!s.check(0, 0, at(base, 600)));
        // The wait restarts once a reached peer is down again.
        assert!(!s.check(0, 1, at(base, 601)));
        assert!(!s.check(0, 0, at(base, 610)));
        assert!(!s.check(0, 1, at(base, 611)));
        assert!(!s.check(0, 1, at(base, 630)));
        assert!(s.check(0, 1, at(base, 631)));
    }
}
