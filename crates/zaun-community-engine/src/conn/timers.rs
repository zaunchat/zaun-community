//! When each connection next needs the engine's timers: its unbound or closing deadline, its
//! stall deadline, its open fragment reassemblies, its acknowledged cursor to write, its held
//! pushes (`push.hold`), and the moment its live session turns inactive (presence, §10.5).
//!
//! One min-heap entry per connection, so a tick visits only the connections that are due.
//! Eviction: an entry leaves the heap when its time comes; one superseded by an earlier
//! entry for the same connection (or left by a connection since removed) is then skipped.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::conn::{ACTIVE_MS, ConnState, ConnTable};
use crate::transport::TransportRef;

/// How soon to look again while fragment reassemblies are open (they expire after 60 s).
pub const REASSEMBLY_POLL_MS: u64 = 1_000;

/// The connections' timer entries, earliest first.
#[derive(Debug, Default)]
pub struct Timers {
    heap: BinaryHeap<Reverse<(u64, TransportRef)>>,
}

impl ConnState {
    /// When this connection next needs its timers after `now`, if ever while nothing else
    /// changes it.
    #[must_use]
    pub fn next_timer(&self, now: u64) -> Option<u64> {
        let poll = (self.reassembler.open_count() > 0).then(|| now + REASSEMBLY_POLL_MS);
        let live = self.version.is_some() && !self.closing && !self.flow.stalled;
        let inactive = (live && self.flow.active(now))
            .then(|| self.flow.last_active_ms.saturating_add(ACTIVE_MS + 1));
        let pq = self
            .pq_off_since
            .filter(|_| !self.closing)
            .map(|since| since.saturating_add(crate::conn::PQ_WAIT_MS));
        [
            pq,
            self.deadline,
            self.flow.stall_deadline(),
            self.flow.persist_due(),
            self.flow.held_until(now),
            poll,
            inactive,
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

impl ConnTable {
    /// Makes connection `tref`'s timers run at `at` at the latest: a later time than the
    /// one it has is kept for when that one comes.
    pub(crate) fn schedule(&mut self, tref: &TransportRef, at: Option<u64>) {
        let Some(at) = at else {
            return;
        };
        let Some(conn) = self.map.get_mut(tref) else {
            return;
        };
        if conn.timer_at.is_some_and(|t| t <= at) {
            return;
        }
        conn.timer_at = Some(at);
        self.timers.heap.push(Reverse((at, tref.clone())));
    }

    /// The connections whose timers are due at `now`, each marked for the next pass, which
    /// schedules them again.
    pub(crate) fn take_due(&mut self, now: u64) -> Vec<TransportRef> {
        let mut due = Vec::new();
        while let Some(Reverse((at, _))) = self.timers.heap.peek()
            && *at <= now
        {
            let Some(Reverse((at, tref))) = self.timers.heap.pop() else {
                break;
            };
            let Some(conn) = self.map.get_mut(&tref) else {
                continue;
            };
            if conn.timer_at == Some(at) {
                conn.timer_at = None;
                due.push(tref);
            }
        }
        for tref in &due {
            self.touch(tref);
        }
        due
    }

    /// The earliest timer entry: a lower bound of when a connection's timers are next due
    /// (a superseded entry may come first and is then skipped).
    #[must_use]
    pub(crate) fn next_due(&self) -> Option<u64> {
        self.timers.heap.peek().map(|Reverse((at, _))| *at)
    }
}
