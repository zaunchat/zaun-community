//! One connection to one host (§6): state, outbound queue and accessors.

mod incarnation;
mod outbound;
mod receive;
mod respond;
mod sync;
mod timers;
mod view;
mod welcome;

use std::collections::VecDeque;
use std::fmt;

use super::ack::AckClock;
use super::pending::PendingTable;
use super::{CursorTable, SessionConfig, VerifiedWelcome, WelcomeError};
use crate::command::object::Binding;
use crate::framing::Reassembler;
use crate::ids::{Challenge, ChannelId, CommunityId, RequestId};
use crate::signed::ValidPair;

/// Where the session is in its lifecycle (§6.1, §6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// No `session.hello` sent yet.
    Idle,
    /// `session.hello` sent; commands wait for the welcome.
    AwaitingWelcome,
    /// The welcome verified; commands flow.
    Ready,
    /// The welcome failed verification; nothing more may be sent on this session.
    Failed(WelcomeError),
}

/// How long a due `sync.ack` waits for a command to go with (§10.5). A SimpleX connection
/// sends one message at a time, so a command sent right after a lone ack would wait a relay
/// round trip behind it; the cadence (16 frames or 15 s) has room for this. It is the §5.4
/// packing hold, which no frame may exceed.
pub const ACK_LINGER_MS: u64 = 100;

/// A session that sent nothing for this long sends a `sync.ack` with its cursors (§10.5): the
/// host pushes only to members that sent a command or ack within the last 5 minutes.
pub const KEEP_ALIVE_MS: u64 = 4 * 60_000;

/// A session that sent nothing for longer than this was inactive at the host, which left
/// out pushes meanwhile: it sends `sync.resume`, ahead of its next command when one goes at
/// the same moment (§10.5).
pub const RESUME_AFTER_SILENCE_MS: u64 = 5 * 60_000;

/// A sans-IO client session. See the [module documentation](super).
pub struct Session {
    config: SessionConfig,
    state: SessionState,
    welcome: Option<VerifiedWelcome>,
    /// The latest `session.hello`'s id and nonce, for later answers to its resends.
    hello_sent: Option<(RequestId, crate::ids::Nonce)>,
    /// The `held_descriptor` the latest hello named (§6.2).
    held_sent: Option<crate::ids::DescriptorHash>,
    binding: Option<Binding>,
    /// The host, and its database's incarnation, the cursors belong to (§6.3), kept across
    /// hellos.
    incarnation: Option<(crate::ids::HostId, crate::ids::Incarnation)>,
    pending: PendingTable,
    reassembler: Reassembler,
    cursors: CursorTable,
    ack: AckClock,
    /// Recent `sync.ack` request ids and the channels each carried. Their responses are not
    /// counted as frames; a transient refusal schedules `ack_retry_ms`.
    ack_ids: VecDeque<(RequestId, Vec<ChannelId>)>,
    /// When a new `sync.ack` replaces one the host refused (§10.5); at most one at a time.
    ack_retry_ms: Option<u64>,
    /// When the cadence first made an ack due: it waits [`ACK_LINGER_MS`] for a command to go
    /// with, so the two share a SimpleX message instead of the command queueing behind it.
    ack_ripe_ms: Option<u64>,
    /// `sync.resume` requests awaiting their response.
    resumes_in_flight: usize,
    gap_pending: bool,
    /// The host said it left out pushes (`sync.resume_hint`): a resume is owed even if a
    /// page that lands meanwhile clears `gap_pending`.
    resume_owed: bool,
    /// `sync.events` requests continuing streams a `sync.resume` (or such a request) left
    /// with `has_more`, sent on the next input.
    follow_ups: Vec<crate::command::sync::Events>,
    transmit: VecDeque<String>,
    /// When the host last sent anything (a whole frame or a fragment): resends wait while
    /// it is still sending (§7.3).
    heard_ms: Option<u64>,
    /// When this session last sent a command, ack or signal (the keep-alive, §10.5).
    sent_ms: Option<u64>,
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

    /// The bound community, else the configured target.
    fn community_id(&self) -> Option<CommunityId> {
        self.binding
            .map(|b| b.community_id)
            .or(self.config.community_id)
    }
}
