//! The state of one connection (`ConnState`) and what it remembers of hellos and unbound records.

use std::collections::VecDeque;

use zaun_community_protocol::event::RemovalReason;
use zaun_community_protocol::framing::Reassembler;
use zaun_community_protocol::ids::{Challenge, CommunityId, DescriptorHash, MemberId, RequestId};

use crate::service::HelloProof;
use crate::transport::TransportRef;

use crate::conn::flow::Flow;

/// How long a connection that lost post-quantum (a ratchet re-sync) waits for it to come back
/// before it is closed. The re-sync's `EREADY` exchange, which restores it, takes a relay round
/// trip or two.
pub const PQ_WAIT_MS: u64 = 60_000;

/// Most idempotency records kept for one unbound connection (§7.3, `(connection, request_id)`).
pub const UNBOUND_RECORDS: usize = 32;
/// A host challenge is valid for 10 minutes (§6.2).
pub const CHALLENGE_MS: u64 = 10 * 60_000;
/// Most recent answers remembered per connection ([`ConnState::answered`]).
pub const ANSWERED_MAX: usize = 32;
/// How long a resend of a request already answered on the same connection is left
/// unanswered (§7.3). SimpleX delivers in order, so the first answer reaches the client
/// before anything sent after it; a second copy would only queue behind it. Past this, a
/// resend is answered again, in case the client lost the first answer.
pub const REPEAT_QUIET_MS: u64 = 30_000;

/// The `session.hello` that issued the current challenge: a resend with the same
/// `request_id` and body hash gets that challenge again (§7.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedHello {
    /// The hello's id.
    pub request_id: RequestId,
    /// The hello body's hash.
    pub body_hash: [u8; 32],
    /// The challenge it was given.
    pub challenge: Challenge,
    /// The proof its welcome carried.
    pub proof: Option<HelloProof>,
}

/// A request this connection answered, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    /// The request's id.
    pub request_id: RequestId,
    /// Its body hash.
    pub body_hash: [u8; 32],
    /// When it was answered.
    pub at: u64,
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
    /// The descriptor the client holds since the latest welcome (§6.2).
    pub held_pair: Option<DescriptorHash>,
    /// Unbound deadline, or the time a closing connection is deleted.
    pub deadline: Option<u64>,
    /// The binding ended; the connection is deleted at `deadline`.
    pub closing: bool,
    /// The one plain-language notice was sent (§5.3).
    pub notice_sent: bool,
    /// Idempotency records while unbound.
    pub unbound_records: VecDeque<UnboundRecord>,
    /// Requests answered lately, newest last (at most [`ANSWERED_MAX`]).
    pub answered: VecDeque<Answered>,
    /// Flow control.
    pub flow: Flow,
    /// Why the member was removed, on a closing connection that waits for its client's next
    /// hello to say so again (§6.1).
    pub removed: Option<RemovalReason>,
    /// Since when the ratchet lacks the post-quantum KEM both ways (a re-sync): nothing is sent
    /// meanwhile, pushes wait in the flow queue, and the connection closes at
    /// [`PQ_WAIT_MS`] (`pq.rs`).
    pub pq_off_since: Option<u64>,
    /// Listed among the connections the engine's next pass looks at (`touched.rs`).
    pub(super) touched: bool,
    /// The time of this connection's live entry among the timers (`timers.rs`).
    pub(super) timer_at: Option<u64>,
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
            held_pair: None,
            deadline: None,
            closing: false,
            notice_sent: false,
            unbound_records: VecDeque::new(),
            answered: VecDeque::new(),
            flow: Flow::new(window),
            removed: None,
            pq_off_since: None,
            touched: false,
            timer_at: None,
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

    /// Whether a frame may be sent now: never while post-quantum is off (ADR-0017).
    #[must_use]
    pub const fn quantum_safe(&self) -> bool {
        self.pq_off_since.is_none()
    }

    /// The current challenge if still valid at `now`.
    #[must_use]
    pub fn valid_challenge(&self, now: u64) -> Option<Challenge> {
        self.challenge
            .filter(|(_, at)| now.saturating_sub(*at) <= CHALLENGE_MS)
            .map(|(c, _)| c)
    }

    /// The challenge an earlier send of this same hello was given, if it is still the
    /// current, valid one, and the proof that send got.
    #[must_use]
    pub fn retried_hello(
        &self,
        request_id: RequestId,
        body_hash: &[u8; 32],
        now: u64,
    ) -> Option<(Challenge, Option<HelloProof>)> {
        let h = self.hello.as_ref()?;
        (h.request_id == request_id && h.body_hash == *body_hash)
            .then_some(h.challenge)
            .filter(|c| self.valid_challenge(now) == Some(*c))
            .map(|c| (c, h.proof.clone()))
    }

    /// Whether this same request (id and body) was answered here less than
    /// [`REPEAT_QUIET_MS`] before `now`: its answer is still on its way.
    #[must_use]
    pub fn answer_on_its_way(&self, request_id: RequestId, body_hash: &[u8; 32], now: u64) -> bool {
        self.answered.iter().any(|a| {
            a.request_id == request_id
                && a.body_hash == *body_hash
                && now.saturating_sub(a.at) < REPEAT_QUIET_MS
        })
    }

    /// Notes an answer sent at `at`, evicting the oldest beyond the cap.
    pub fn note_answered(&mut self, answered: Answered) {
        self.answered
            .retain(|a| a.request_id != answered.request_id);
        if self.answered.len() >= ANSWERED_MAX {
            self.answered.pop_front();
        }
        self.answered.push_back(answered);
    }

    /// Stores an unbound idempotency record, evicting the oldest beyond the cap.
    pub fn remember(&mut self, rec: UnboundRecord) {
        if self.unbound_records.len() >= UNBOUND_RECORDS {
            self.unbound_records.pop_front();
        }
        self.unbound_records.push_back(rec);
    }
}
