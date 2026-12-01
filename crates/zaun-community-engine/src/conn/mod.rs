//! In-memory per-connection state (`ConnState`) and the table of open connections.
//!
//! The binding is also persisted in `connections` so it survives a restart; reassembly,
//! the negotiated version, the challenge, unbound idempotency records and flow control are
//! not (`schema.md`).

mod flow;
mod table;

use std::collections::VecDeque;

use zaun_community_protocol::framing::Reassembler;
use zaun_community_protocol::ids::{Challenge, CommunityId, MemberId, RequestId};

use crate::transport::TransportRef;

pub use flow::{ACTIVE_MS, Flow, QUEUE_MAX, Queued, STALL_MS};
pub use table::ConnTable;

/// Most idempotency records kept for one unbound connection (§7.3, `(connection, request_id)`).
pub const UNBOUND_RECORDS: usize = 32;
/// A host challenge is valid for 10 minutes (§6.2).
pub const CHALLENGE_MS: u64 = 10 * 60_000;

/// The `session.hello` that issued the current challenge: a resend with the same
/// `request_id` and body hash gets that challenge again (§7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssuedHello {
    /// The hello's id.
    pub request_id: RequestId,
    /// The hello body's hash.
    pub body_hash: [u8; 32],
    /// The challenge it was given.
    pub challenge: Challenge,
}

/// An idempotency record of an unbound connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnboundRecord {
    /// The command's id.
    pub request_id: RequestId,
    /// The command `type`.
    pub command: String,
    /// The body hash.
    pub body_hash: [u8; 32],
    /// The response envelope JSON.
    pub response: String,
}

/// One connection.
#[derive(Debug)]
pub struct ConnState {
    /// The `connections.conn_id`.
    pub conn_id: i64,
    /// The adapter's handle.
    pub tref: TransportRef,
    /// Fragment reassembly (§5.2).
    pub reassembler: Reassembler,
    /// The negotiated version; `None` before a successful hello (also after a restart).
    pub version: Option<u16>,
    /// The latest challenge and when it was issued; taken when consumed (§4.4).
    pub challenge: Option<(Challenge, u64)>,
    /// The hello that issued `challenge`.
    pub hello: Option<IssuedHello>,
    /// The persisted binding.
    pub binding: Option<(CommunityId, MemberId)>,
    /// Unbound deadline, or the time a closing connection is deleted.
    pub deadline: Option<u64>,
    /// The binding ended; the connection is deleted at `deadline`.
    pub closing: bool,
    /// The one plain-language notice was sent (§5.3).
    pub notice_sent: bool,
    /// Idempotency records while unbound.
    pub unbound_records: VecDeque<UnboundRecord>,
    /// Flow control.
    pub flow: Flow,
}

impl ConnState {
    /// A fresh connection.
    #[must_use]
    pub fn new(conn_id: i64, tref: TransportRef, window: u32) -> Self {
        Self {
            conn_id,
            tref,
            reassembler: Reassembler::new(),
            version: None,
            challenge: None,
            hello: None,
            binding: None,
            deadline: None,
            closing: false,
            notice_sent: false,
            unbound_records: VecDeque::new(),
            flow: Flow::new(window),
        }
    }

    /// Whether events may be pushed now: negotiated, bound, not closing, active, not stalled.
    #[must_use]
    pub fn pushable(&self, now: u64) -> bool {
        self.version.is_some()
            && self.binding.is_some()
            && !self.closing
            && !self.flow.stalled
            && self.flow.active(now)
    }

    /// The current challenge if still valid at `now`.
    #[must_use]
    pub fn valid_challenge(&self, now: u64) -> Option<Challenge> {
        self.challenge
            .filter(|(_, at)| now.saturating_sub(*at) <= CHALLENGE_MS)
            .map(|(c, _)| c)
    }

    /// The challenge an earlier send of this same hello was given, if it is still the
    /// current, valid one.
    #[must_use]
    pub fn retried_hello(
        &self,
        request_id: RequestId,
        body_hash: &[u8; 32],
        now: u64,
    ) -> Option<Challenge> {
        let h = self.hello?;
        (h.request_id == request_id && h.body_hash == *body_hash)
            .then_some(h.challenge)
            .filter(|c| self.valid_challenge(now) == Some(*c))
    }

    /// Stores an unbound idempotency record, evicting the oldest beyond the cap.
    pub fn remember(&mut self, rec: UnboundRecord) {
        if self.unbound_records.len() >= UNBOUND_RECORDS {
            self.unbound_records.pop_front();
        }
        self.unbound_records.push_back(rec);
    }
}
