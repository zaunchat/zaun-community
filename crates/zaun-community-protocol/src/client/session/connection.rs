//! [`Session`]: one connection to one host (§6): state, outbound queue and accessors.

use std::collections::VecDeque;
use std::fmt;

use super::state::SessionState;
use crate::client::ack::AckClock;
use crate::client::pending::PendingTable;
use crate::client::{CursorTable, SessionConfig, VerifiedWelcome};
use crate::command::object::Binding;
use crate::framing::Reassembler;
use crate::ids::{Challenge, ChannelId, CommunityId, RequestId};
use crate::signed::ValidPair;

/// A sans-IO client session. See the [module documentation](crate::client).
pub struct Session {
    pub(super) config: SessionConfig,
    pub(super) state: SessionState,
    pub(super) welcome: Option<VerifiedWelcome>,
    /// The latest `session.hello`'s id and nonce, for later answers to its resends.
    pub(super) hello_sent: Option<(RequestId, crate::ids::Nonce)>,
    /// The `held_descriptor` the latest hello named (§6.2).
    pub(super) held_sent: Option<crate::ids::DescriptorHash>,
    pub(super) binding: Option<Binding>,
    /// The host, and its database's incarnation, the cursors belong to (§6.3), kept across
    /// hellos.
    pub(super) incarnation: Option<(crate::ids::HostId, crate::ids::Incarnation)>,
    pub(super) pending: PendingTable,
    pub(super) reassembler: Reassembler,
    pub(super) cursors: CursorTable,
    pub(super) ack: AckClock,
    /// Recent `sync.ack` request ids and the channels each carried. Their responses are not
    /// counted as frames; a transient refusal schedules `ack_retry_ms`.
    pub(super) ack_ids: VecDeque<(RequestId, Vec<ChannelId>)>,
    /// When a new `sync.ack` replaces one the host refused (§10.5); at most one at a time.
    pub(super) ack_retry_ms: Option<u64>,
    /// When the cadence first made an ack due: it waits [`ACK_LINGER_MS`](super::ACK_LINGER_MS) for a command to go
    /// with, so the two share a SimpleX message instead of the command queueing behind it.
    pub(super) ack_ripe_ms: Option<u64>,
    /// `sync.resume` requests awaiting their response.
    pub(super) resumes_in_flight: usize,
    pub(super) gap_pending: bool,
    /// The host said it left out pushes (`sync.resume_hint`): a resume is owed even if a
    /// page that lands meanwhile clears `gap_pending`.
    pub(super) resume_owed: bool,
    /// `sync.events` requests continuing streams a `sync.resume` (or such a request) left
    /// with `has_more`, sent on the next input.
    pub(super) follow_ups: Vec<crate::command::sync::Events>,
    pub(super) transmit: VecDeque<String>,
    /// When the host last sent anything (a whole frame or a fragment): resends wait while
    /// it is still sending (§7.3).
    pub(super) heard_ms: Option<u64>,
    /// When this session last sent a command, ack or signal (the keep-alive, §10.5).
    pub(super) sent_ms: Option<u64>,
    /// Whether the transport can reach a relay (`transport.rs`); resends wait while not.
    pub(super) transport_up: bool,
    /// Resends at once after an outage, at most (`budget.rs`).
    pub(super) budget: crate::client::budget::ResendBudget,
    /// When to say hello again because the host restarted (`lost.rs`).
    pub(super) rehello_at: Option<u64>,
    /// What the session sent on its own (`stats.rs`).
    pub(super) stats: super::SessionStats,
}

impl fmt::Debug for Session {
    /// Shows no envelope text: pending bodies and queued texts may hold an invitation secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("state", &self.state)
            .field("version", &self.negotiated_version())
            .field("binding", &self.binding)
            .field("pending", &self.pending.len())
            .field("transmit", &self.transmit.len())
            .field("member_cursor", &self.cursors.member())
            .finish_non_exhaustive()
    }
}

impl Session {
    /// A session that has sent nothing yet; call [`Session::hello`] first.
    #[must_use]
    pub fn new(config: SessionConfig) -> Self {
        let ack = AckClock::new(
            config.ack_every_frames,
            config.ack_every_signals,
            config.ack_every_ms,
        );
        Self {
            binding: config.binding,
            config,
            state: SessionState::Idle,
            welcome: None,
            hello_sent: None,
            held_sent: None,
            incarnation: None,
            pending: PendingTable::default(),
            reassembler: Reassembler::new(),
            cursors: CursorTable::default(),
            ack,
            ack_ids: VecDeque::new(),
            ack_retry_ms: None,
            ack_ripe_ms: None,
            resumes_in_flight: 0,
            gap_pending: false,
            resume_owed: false,
            follow_ups: Vec::new(),
            transmit: VecDeque::new(),
            heard_ms: None,
            sent_ms: None,
            transport_up: true,
            budget: crate::client::budget::ResendBudget::default(),
            rehello_at: None,
            stats: super::SessionStats::default(),
        }
    }

    /// The lifecycle state.
    #[must_use]
    pub const fn state(&self) -> &SessionState {
        &self.state
    }

    /// The verified welcome of the current hello.
    #[must_use]
    pub const fn welcome(&self) -> Option<&VerifiedWelcome> {
        self.welcome.as_ref()
    }

    /// The verified descriptor and delegation; persist its `state()` (§4.3 rule 5).
    #[must_use]
    pub fn community(&self) -> Option<&ValidPair> {
        self.welcome.as_ref().and_then(|w| w.community.as_ref())
    }

    /// Holds `pair` (a verified signed descriptor and delegation) for this connection's
    /// community: the next hello names it, so its welcome may leave it out (§6.2). For a
    /// creator, whose welcome carried no pair.
    pub fn hold_pair(&mut self, pair: (crate::json::SignedJson, crate::json::SignedJson)) {
        self.config.held_pair = Some(pair);
    }

    /// The connection's binding, from the welcome or a successful create/redeem/request.
    #[must_use]
    pub const fn binding(&self) -> Option<Binding> {
        self.binding
    }

    /// The negotiated protocol version.
    #[must_use]
    pub fn negotiated_version(&self) -> Option<u16> {
        self.welcome.as_ref().map(|w| w.version)
    }

    /// The challenge to sign into a `MemberKeyRegistration` (§4.4).
    #[must_use]
    pub fn host_challenge(&self) -> Option<Challenge> {
        self.welcome.as_ref().map(|w| w.host_challenge)
    }

    /// The stream cursors (§10).
    #[must_use]
    pub const fn cursors(&self) -> &CursorTable {
        &self.cursors
    }

    /// The stream cursors, for seeding after a snapshot or history paging.
    pub const fn cursors_mut(&mut self) -> &mut CursorTable {
        &mut self.cursors
    }

    /// Unanswered requests (hello and commands).
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// The next transport text to send, in order.
    pub fn poll_transmit(&mut self) -> Option<String> {
        self.transmit.pop_front()
    }

    /// Every queued transport text, in order.
    pub fn drain_transmit(&mut self) -> Vec<String> {
        self.transmit.drain(..).collect()
    }

    /// Keeps at most the `max` newest queued texts, while the caller holds them back (a
    /// connection waiting for post-quantum): the oldest go first. Nothing tracked is lost: the
    /// session resends unanswered requests, and acks carry the cursors again. Returns how many
    /// were dropped.
    pub fn hold_transmit(&mut self, max: usize) -> usize {
        let extra = self.transmit.len().saturating_sub(max);
        self.transmit.drain(..extra);
        extra
    }

    /// The bound community, else the configured target.
    pub(super) fn community_id(&self) -> Option<CommunityId> {
        self.binding
            .map(|b| b.community_id)
            .or(self.config.community_id)
    }
}
