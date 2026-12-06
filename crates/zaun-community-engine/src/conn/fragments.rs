//! Fragment reassembly before a connection binds (specification §5.2, §12): such a
//! connection keeps one open reassembly of at most [`UNBOUND_FRAME`] bytes (the protocol's
//! `max_frame` when the host lets others create communities, whose `community.create` may be
//! that large), and all of them together hold at most [`UNBOUND_BUFFERED`] bytes: past it,
//! the oldest reassembly anywhere is discarded. A bound connection gets the §5.2 limits.

use std::collections::VecDeque;

use zaun_community_protocol::framing::{Fragment, Pushed, Reassembler};
use zaun_community_protocol::limits::MAX_FRAME;

use crate::conn::ConnTable;
use crate::transport::TransportRef;

/// The largest envelope an unbound connection may send in fragments when nobody but the
/// host's operator creates communities: every other unbound command (`invite.redeem`,
/// `membership.request`, `migration.reauth`, `session.hello`) is far smaller.
pub const UNBOUND_FRAME: usize = 32 * 1024;
/// Fragment bytes buffered for all unbound connections together.
pub const UNBOUND_BUFFERED: usize = 16 * 1024 * 1024;
/// Start records kept before stale ones are dropped.
const STARTS_MAX: usize = 4_096;

/// The reassembler of a connection that has not bound.
#[must_use]
pub fn unbound_reassembler(open_creation: bool) -> Reassembler {
    let max_frame = if open_creation {
        MAX_FRAME
    } else {
        UNBOUND_FRAME
    };
    Reassembler::with_limits(max_frame, 1)
}

/// The bytes buffered for unbound connections and when each of their reassemblies started,
/// oldest first (entries go stale when a reassembly completes; they are checked on use).
#[derive(Debug, Default)]
pub struct UnboundFragments {
    pub(super) bytes: usize,
    pub(super) starts: VecDeque<(u64, TransportRef)>,
}

impl UnboundFragments {
    /// Bytes buffered for unbound connections.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Notes a reassembly of `tref` that started at `at`; `prune` drops stale records when
    /// there are too many.
    pub(super) fn started(
        &mut self,
        at: u64,
        tref: TransportRef,
        prune: impl Fn(&(u64, TransportRef)) -> bool,
    ) {
        if self.starts.len() >= STARTS_MAX {
            self.starts.retain(prune);
        }
        self.starts.push_back((at, tref));
    }
}

impl ConnTable {
    /// Gives connection `tref` a fresh reassembler: the §5.2 one when bound, the unbound one
    /// (`open_creation`: whether others may create communities here) otherwise.
    pub fn reset_reassembler(&mut self, tref: &TransportRef, open_creation: bool) {
        let Some(conn) = self.map.get_mut(tref) else {
            return;
        };
        let fresh = if conn.binding.is_some() {
            Reassembler::new()
        } else {
            unbound_reassembler(open_creation)
        };
        let old = std::mem::replace(&mut conn.reassembler, fresh);
        if conn.binding.is_none() {
            self.release(old.buffered_bytes());
        }
    }

    /// Pushes a fragment received on `tref` (§5.2). An unbound connection's bytes count
    /// against the shared budget, and past it the oldest unbound reassembly is discarded
    /// (possibly this one).
    pub fn push_fragment(
        &mut self,
        tref: &TransportRef,
        fragment: Fragment<'_>,
        now: u64,
    ) -> Option<Pushed> {
        // An open reassembly needs the timers (expiry).
        self.touch(tref);
        let conn = self.map.get_mut(tref)?;
        if conn.binding.is_some() {
            return Some(conn.reassembler.push(fragment, now));
        }
        let (before, first) = (
            conn.reassembler.buffered_bytes(),
            conn.reassembler.oldest_started(),
        );
        let pushed = conn.reassembler.push(fragment, now);
        let (after, started) = (
            conn.reassembler.buffered_bytes(),
            conn.reassembler.oldest_started(),
        );
        let budget = &mut self.unbound_fragments;
        budget.bytes = budget.bytes.saturating_sub(before).saturating_add(after);
        if let Some(at) = started.filter(|s| Some(*s) != first) {
            let map = &self.map;
            budget.started(at, tref.clone(), |(at, t)| {
                map.get(t).is_some_and(|c| {
                    c.binding.is_none() && c.reassembler.oldest_started() == Some(*at)
                })
            });
        }
        while self.unbound_fragments.bytes > UNBOUND_BUFFERED && self.evict_oldest() {}
        Some(pushed)
    }

    /// Discards the oldest unbound reassembly still open; `false` when there is none.
    fn evict_oldest(&mut self) -> bool {
        while let Some((at, tref)) = self.unbound_fragments.starts.pop_front() {
            let Some(conn) = self.map.get_mut(&tref) else {
                continue;
            };
            if conn.binding.is_none() && conn.reassembler.oldest_started() == Some(at) {
                let freed = conn.reassembler.drop_oldest();
                self.release(freed);
                return true;
            }
        }
        false
    }

    /// Expires connection `tref`'s reassemblies at `now` (§5.2).
    pub fn expire_fragments_of(&mut self, tref: &TransportRef, now: u64) {
        let Some(conn) = self.map.get_mut(tref) else {
            return;
        };
        let before = conn.reassembler.buffered_bytes();
        conn.reassembler.expire(now);
        let freed = before.saturating_sub(conn.reassembler.buffered_bytes());
        if conn.binding.is_none() {
            self.release(freed);
        }
    }

    /// Expires every connection's reassemblies at `now` (§5.2) and recounts the unbound
    /// bytes.
    pub fn expire_fragments(&mut self, now: u64) {
        let mut bytes = 0;
        for conn in self.map.values_mut() {
            conn.reassembler.expire(now);
            if conn.binding.is_none() {
                bytes += conn.reassembler.buffered_bytes();
            }
        }
        self.unbound_fragments.bytes = bytes;
    }

    /// Fragment bytes buffered for unbound connections.
    #[must_use]
    pub const fn unbound_fragment_bytes(&self) -> usize {
        self.unbound_fragments.bytes()
    }

    pub(super) fn release(&mut self, bytes: usize) {
        self.unbound_fragments.bytes = self.unbound_fragments.bytes.saturating_sub(bytes);
    }
}
