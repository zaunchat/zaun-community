//! Session configuration: who the host must be, which community it must prove, and the
//! caller's persisted verifier state.

use super::{CLIENT_CAPABILITIES, DEFAULT_TEXT_BUDGET, Dialled, RetryPolicy};
use crate::command::object::Binding;
use crate::crypto;
use crate::envelope::VersionRange;
use crate::ids::{CommunityId, HostId};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::signed::{AcceptedState, SignedRootRotation};

/// The host the client expects to reach. The welcome's host key must match (§4.5, §8.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedHost {
    /// A known host key (from a delegation the owner signed, or a stored session).
    Key(PublicKey),
    /// A host id (from an invitation link or the host's advertised info).
    Id(HostId),
}

impl ExpectedHost {
    /// Whether `key` is this host.
    #[must_use]
    pub fn matches(&self, key: &PublicKey) -> bool {
        match self {
            Self::Key(expected) => expected == key,
            Self::Id(id) => crypto::host_id(key) == *id,
        }
    }
}

/// Everything a [`super::Session`] needs besides the transport.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// The host the welcome must come from.
    pub host: ExpectedHost,
    /// The community the host must prove (invitation target, or the bound community).
    /// `None` only for an unbound connection with no target (before `community.create`).
    pub community_id: Option<CommunityId>,
    /// The address this connection was made to (§4.2 field 5). [`Dialled::Unknown`] (the
    /// default) refuses every welcome that proves a community.
    pub dialled: Dialled,
    /// The connection's binding from an earlier session, if any (restart persistence).
    pub binding: Option<Binding>,
    /// The caller's stored anti-rollback state for the community (§4.3 rule 5).
    pub accepted: Option<AcceptedState>,
    /// The full rotation chain from the genesis key, if the caller has it (§4.6). A verified
    /// welcome replaces it with the chain that verified (`ValidPair::chain().links()`), which
    /// the caller persists with [`Self::accepted`].
    pub rotations: Vec<SignedRootRotation>,
    /// The signed descriptor and delegation of the community, as verified before (a stored
    /// [`crate::signed::ValidPair`]): the hello names it and the host may leave it out of the
    /// welcome; it is then verified again as if the host had sent it (§6.2).
    pub held_pair: Option<(SignedJson, SignedJson)>,
    /// The versions offered in `session.hello`.
    pub versions: VersionRange,
    /// The capabilities offered in `session.hello`.
    pub capabilities: Vec<String>,
    /// Per-message text budget for framing (§5.1), from the transport adapter.
    pub text_budget: usize,
    /// Retry schedule (§7.3).
    pub retry: RetryPolicy,
    /// Ack after this many received frames (§10.5: at most 16).
    pub ack_every_frames: u32,
    /// Ack after this many received signal-only frames (§10.5: at most 8, the host's cap on
    /// signals sent without an ack).
    pub ack_every_signals: u32,
    /// Ack this long after the first frame not yet acked (§10.5: at most 15 s).
    pub ack_every_ms: u64,
    /// With `ack.prompt` in the welcome (§10.5): ack after this many received messages,
    /// frames and signal-only ones together (at most 4, half of what the host sends past an
    /// ack), …
    pub ack_prompt_messages: u32,
    /// … and this long after the first event frame not yet acked (at most 2 s).
    pub ack_prompt_ms: u64,
    /// Keep receiving live pushes while idle (§10.5): a `sync.ack` after
    /// [`super::KEEP_ALIVE_MS`] without sending anything, and a `sync.resume` after
    /// [`super::RESUME_AFTER_SILENCE_MS`]. A client that only sends now and then and catches
    /// up itself turns it off.
    pub keep_alive: bool,
    /// A live consumer (a hosted bot): history is never read as if it were new. A channel
    /// the session has no cursor for starts at its first live event, and at its head when a
    /// `sync.resume` lists it as `new`, instead of at its floor; a stream the host cannot
    /// repair (`RESYNC_REQUIRED`) skips to its held events and goes on. The caller seeds and
    /// persists the cursors itself ([`super::Session::cursors_mut`]). Off by default: an
    /// application shows history and pages it.
    pub live_only: bool,
}

impl SessionConfig {
    /// Defaults for `host` and `community_id`: version 1, `frag`, the §7.3 schedule, the
    /// §10.5 ack cadence (16 frames / 15 s, 8 signal-only frames; with `ack.prompt`, 4
    /// messages / 2 s) and the keep-alive.
    #[must_use]
    pub fn new(host: ExpectedHost, community_id: Option<CommunityId>) -> Self {
        Self {
            host,
            community_id,
            dialled: Dialled::Unknown,
            binding: None,
            accepted: None,
            rotations: Vec::new(),
            held_pair: None,
            versions: VersionRange::CURRENT,
            capabilities: CLIENT_CAPABILITIES
                .iter()
                .map(|c| (*c).to_owned())
                .collect(),
            text_budget: DEFAULT_TEXT_BUDGET,
            retry: RetryPolicy::SPEC,
            ack_every_frames: 16,
            ack_every_signals: 8,
            ack_every_ms: 15_000,
            ack_prompt_messages: 4,
            ack_prompt_ms: 2_000,
            keep_alive: true,
            live_only: false,
        }
    }
}
