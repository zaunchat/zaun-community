//! The SimpleX side's watchdog: when no member frame has arrived for [`SILENT_MS`] after
//! frames were arriving, the host logs it once (and once more when they come back).
//!
//! A host whose relay subscriptions were lost hears nothing while every thread idles and every
//! relay connection is up (zaun-host 0.4.2 on the dev host: a relay outage, two `another client
//! took its queue`, then silence). A quiet community looks the same from here, so this only
//! warns; the remedy is in simplex-client, which subscribes such queues again.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use zaun_community_engine::clock::Clock;

/// How long without a member frame before the warning.
pub const SILENT_MS: u64 = 15 * 60_000;

/// When the last member frame arrived, shared by the reader thread and the engine thread.
pub struct Silence {
    clock: Arc<dyn Clock>,
    /// Wall ms of the last frame; 0 before the first.
    last_ms: AtomicU64,
    warned: AtomicBool,
}

impl std::fmt::Debug for Silence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Silence")
            .field("last_ms", &self.last_ms)
            .finish_non_exhaustive()
    }
}

/// What the engine thread logs.
#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    /// No frame for this long.
    Silent { for_ms: u64 },
    /// Frames again, after a silence that was logged.
    Back,
}

impl Silence {
    /// Nothing heard yet, on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            last_ms: AtomicU64::new(0),
            warned: AtomicBool::new(false),
        }
    }

    /// A member frame arrived (the reader thread).
    pub fn heard(&self) {
        let now_ms = self.clock.now_ms();
        self.last_ms.store(now_ms.max(1), Ordering::Release);
    }

    /// What to log now, if anything (the engine thread, on its ticks).
    pub fn check(&self) -> Option<Notice> {
        let now_ms = self.clock.now_ms();
        let last = self.last_ms.load(Ordering::Acquire);
        if last == 0 {
            return None;
        }
        let for_ms = now_ms.saturating_sub(last);
        let warned = self.warned.load(Ordering::Acquire);
        if for_ms >= SILENT_MS && !warned {
            self.warned.store(true, Ordering::Release);
            return Some(Notice::Silent { for_ms });
        }
        if for_ms < SILENT_MS && warned {
            self.warned.store(false, Ordering::Release);
            return Some(Notice::Back);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use zaun_community_engine::clock::ManualClock;

    #[test]
    fn a_silence_after_traffic_is_logged_once_and_its_end_once() {
        let clock = Arc::new(ManualClock::new(0));
        let s = Silence::new(Arc::clone(&clock) as _);
        // Nothing heard yet: a host nobody has joined is not silent.
        clock.set(SILENT_MS * 4);
        assert_eq!(s.check(), None);
        clock.set(1_000);
        s.heard();
        clock.set(1_000 + SILENT_MS - 1);
        assert_eq!(s.check(), None);
        clock.set(1_000 + SILENT_MS);
        assert_eq!(s.check(), Some(Notice::Silent { for_ms: SILENT_MS }));
        clock.set(1_000 + 3 * SILENT_MS);
        assert_eq!(s.check(), None);
        s.heard();
        clock.advance(5);
        assert_eq!(s.check(), Some(Notice::Back));
        assert_eq!(s.check(), None);
    }
}
