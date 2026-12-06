//! Fragment reassembly before a connection binds (specification §5.2, §12): such a
//! connection keeps one open reassembly of at most [`UNBOUND_FRAME`] bytes (the protocol's
//! `max_frame` when the host lets others create communities, whose `community.create` may be
//! that large), and all of them together hold at most [`UNBOUND_BUFFERED`] bytes: past it,
//! the oldest reassembly anywhere is discarded. A bound connection gets the §5.2 limits.

use std::collections::VecDeque;

use zaun_community_protocol::framing::Reassembler;
use zaun_community_protocol::limits::MAX_FRAME;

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
