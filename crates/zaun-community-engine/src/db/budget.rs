//! The budget of an expensive read (`message.search`, specification §8.5): SQLite's progress
//! handler on the writer connection interrupts a statement that runs past it, so one heavy
//! query cannot stall the engine thread. Every command shares that thread and connection.
//!
//! The handler runs every [`OPS_PER_TICK`] virtual-machine steps of every statement, and does
//! nothing unless a [`Budget::arm`] guard is alive. An armed budget runs out after `ticks`
//! calls (a deterministic bound on work) or once the [`Clock`] passes its deadline, whichever
//! comes first; every statement after that fails with `SQLITE_INTERRUPT` until the guard drops,
//! and [`Armed::tripped`] tells the caller its error came from the budget.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::Connection;

use crate::clock::Clock;

/// Virtual-machine steps between two calls of the handler.
pub const OPS_PER_TICK: i32 = 1_000;

/// How much one search may spend (`Engine::set_search_budget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Handler calls, each [`OPS_PER_TICK`] steps: 30 000 (30 million steps).
    pub ticks: u64,
    /// Wall-clock time through the engine's clock: 250 ms.
    pub ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            ticks: 30_000,
            ms: 250,
        }
    }
}

/// The shared state of the writer connection's progress handler.
#[derive(Clone)]
pub struct Budget {
    inner: Arc<Inner>,
}

struct Inner {
    armed: AtomicBool,
    tripped: AtomicBool,
    ticks_left: AtomicU64,
    deadline_ms: AtomicU64,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Budget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Budget")
            .field("armed", &self.inner.armed.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Budget {
    /// A budget that reads time from `clock`; disarmed.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            inner: Arc::new(Inner {
                armed: AtomicBool::new(false),
                tripped: AtomicBool::new(false),
                ticks_left: AtomicU64::new(0),
                deadline_ms: AtomicU64::new(0),
                clock,
            }),
        }
    }

    /// Installs the handler on `conn` (the writer's).
    ///
    /// # Errors
    /// SQLite errors.
    pub(crate) fn install(&self, conn: &mut Connection) -> rusqlite::Result<()> {
        let inner = Arc::clone(&self.inner);
        conn.progress_handler(OPS_PER_TICK, Some(move || inner.spent()))
    }

    /// Arms the budget with `limits` until the guard drops.
    #[must_use]
    pub fn arm(&self, limits: Limits) -> Armed<'_> {
        let i = &self.inner;
        i.ticks_left.store(limits.ticks, Ordering::Relaxed);
        let deadline = i.clock.now_ms().saturating_add(limits.ms);
        i.deadline_ms.store(deadline, Ordering::Relaxed);
        i.tripped.store(false, Ordering::Relaxed);
        i.armed.store(true, Ordering::Release);
        Armed { budget: self }
    }
}

impl Inner {
    /// The handler: `true` interrupts the running statement.
    fn spent(&self) -> bool {
        if !self.armed.load(Ordering::Acquire) {
            return false;
        }
        let left = self.ticks_left.load(Ordering::Relaxed);
        let spent = left == 0 || self.clock.now_ms() > self.deadline_ms.load(Ordering::Relaxed);
        self.ticks_left
            .store(left.saturating_sub(1), Ordering::Relaxed);
        if spent {
            self.tripped.store(true, Ordering::Relaxed);
        }
        spent
    }
}

/// An armed [`Budget`]; dropping it disarms the handler.
#[derive(Debug)]
pub struct Armed<'a> {
    budget: &'a Budget,
}

impl Armed<'_> {
    /// Whether the budget ran out (and interrupted a statement) since it was armed: whatever
    /// failed after that failed for want of budget.
    #[must_use]
    pub fn tripped(&self) -> bool {
        self.budget.inner.tripped.load(Ordering::Relaxed)
    }
}

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        self.budget.inner.armed.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A clock that moves 10 ms each time it is read, as a busy wall clock would.
    struct Ticking(AtomicU64);

    impl Clock for Ticking {
        fn now_ms(&self) -> u64 {
            self.0.fetch_add(10, Ordering::Relaxed)
        }
    }

    const HEAVY: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
        WHERE x < 50000000) SELECT count(*) FROM c";

    #[test]
    fn the_deadline_interrupts_a_statement_however_many_ticks_are_left() {
        let mut conn = Connection::open_in_memory().unwrap();
        let budget = Budget::new(Arc::new(Ticking(AtomicU64::new(0))));
        budget.install(&mut conn).unwrap();
        let armed = budget.arm(Limits {
            ticks: u64::MAX,
            ms: 100,
        });
        let e = conn
            .query_row(HEAVY, [], |r| r.get::<_, i64>(0))
            .unwrap_err();
        assert_eq!(
            e.sqlite_error_code(),
            Some(rusqlite::ErrorCode::OperationInterrupted)
        );
        assert!(armed.tripped());
        drop(armed);
        // Disarmed, the handler lets everything run.
        let small = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
            WHERE x < 100000) SELECT count(*) FROM c";
        assert_eq!(
            conn.query_row(small, [], |r| r.get::<_, i64>(0)).unwrap(),
            100_000
        );
    }

    #[test]
    fn the_ticks_interrupt_a_statement_whatever_the_clock_says() {
        let mut conn = Connection::open_in_memory().unwrap();
        let clock = Arc::new(crate::clock::ManualClock::new(0));
        let budget = Budget::new(clock);
        budget.install(&mut conn).unwrap();
        let armed = budget.arm(Limits {
            ticks: 10,
            ms: u64::MAX,
        });
        assert!(conn.query_row(HEAVY, [], |r| r.get::<_, i64>(0)).is_err());
        assert!(armed.tripped());
    }
}
