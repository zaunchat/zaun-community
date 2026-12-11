//! A bot's own budgets for what the runtime serves itself (ADR-0019 §2, specification §12
//! "Rate limits"): HTTP requests and storage writes per minute. The engine paces a bot's
//! community commands like any member's (and with per-bot budgets of its own); these two
//! never reach the engine, so the runtime paces them, by the generic cell rate algorithm.
//! The state is the bot's, not an instance's: a bot that traps and restarts keeps it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// At most `per_minute` at once, refilled evenly over a minute; 0 refuses everything.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Pace {
    /// When the next token is due (the bucket's theoretical arrival time).
    tat: Option<Instant>,
}

/// The pacing window.
const MINUTE: Duration = Duration::from_secs(60);

impl Pace {
    /// Takes one token at `now`, or says how long to wait for it.
    pub(crate) fn take(&mut self, per_minute: u32, now: Instant) -> Result<(), Duration> {
        if per_minute == 0 {
            return Err(MINUTE);
        }
        let interval = MINUTE / per_minute;
        let tat = self.tat.map_or(now, |t| t.max(now));
        let next = tat + interval;
        let ahead = next.saturating_duration_since(now);
        if ahead > MINUTE {
            return Err(ahead - MINUTE);
        }
        self.tat = Some(next);
        Ok(())
    }
}

/// A bot's HTTP and storage-write budgets, shared by its instances.
#[derive(Debug, Default)]
pub(crate) struct Paces {
    /// `http.fetch` and `http.fetch-stream` requests.
    pub(crate) http: Pace,
    /// `storage` writes: set, set-expiring, delete, increment, compare-and-set.
    pub(crate) writes: Pace,
}

/// [`Paces`], shared.
pub(crate) type SharedPaces = Arc<Mutex<Paces>>;

/// Milliseconds of `d`, at least 1.
pub(crate) fn wait_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_the_whole_minute_then_one_token_per_interval() {
        let t0 = crate::clock::now();
        let mut p = Pace::default();
        for _ in 0..60 {
            p.take(60, t0).unwrap();
        }
        let wait = p.take(60, t0).unwrap_err();
        assert!(
            wait <= Duration::from_secs(1) && wait > Duration::ZERO,
            "{wait:?}"
        );
        assert!(p.take(60, t0 + Duration::from_millis(999)).is_err());
        p.take(60, t0 + Duration::from_secs(1)).unwrap();
        assert!(p.take(60, t0 + Duration::from_secs(1)).is_err());
        // Idle for a minute: the whole burst is back.
        let later = t0 + Duration::from_secs(120);
        for _ in 0..60 {
            p.take(60, later).unwrap();
        }
    }

    #[test]
    fn zero_refuses_and_waits_round_up_to_a_millisecond() {
        let mut p = Pace::default();
        assert_eq!(p.take(0, crate::clock::now()), Err(MINUTE));
        assert_eq!(wait_ms(Duration::from_micros(10)), 1);
    }
}
