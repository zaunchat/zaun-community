//! Command envelope (client → host, §7.1).

use serde::Serialize;
use serde_json::value::RawValue;

use super::{BodyHash, is_mutating};
use crate::ids::{ChannelId, CommunityId, RequestId};
use crate::limits::PROTOCOL_VERSION;

/// Prefix of ephemeral signal commands, which carry `request_id: null` and get no response
/// (§10.5).
pub(super) const SIGNAL_PREFIX: &str = "signal.";

/// `{ "v", "type", "request_id", "community_id", "channel_id"?, "body" }` (§7.1).
///
/// Parse received text with [`super::parse_command`]; serialise with serde (client side).
/// `body` is the command's body object exactly as received, for the `command` module to parse
/// by `type` and for the idempotency hash (§7.3).
#[derive(Debug, Clone, Serialize)]
pub struct CommandEnvelope {
    /// Envelope version.
    pub v: u16,
    /// Command name (§8).
    #[serde(rename = "type")]
    pub kind: String,
    /// Correlation id; `None` (`null`) only for `signal.*` commands.
    pub request_id: Option<RequestId>,
    /// The bound community, or the target of `community.create` / `invite.redeem`; else `null`.
    pub community_id: Option<CommunityId>,
    /// Present for channel-scoped commands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The body object, `{}` when empty.
    pub body: Box<RawValue>,
}

impl CommandEnvelope {
    /// A command at [`PROTOCOL_VERSION`].
    #[must_use]
    pub fn new(
        kind: impl Into<String>,
        request_id: Option<RequestId>,
        community_id: Option<CommunityId>,
        channel_id: Option<ChannelId>,
        body: Box<RawValue>,
    ) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            kind: kind.into(),
            request_id,
            community_id,
            channel_id,
            body,
        }
    }

    /// Whether this is an ephemeral signal (`signal.*`): no response, no idempotency record.
    #[must_use]
    pub fn is_signal(&self) -> bool {
        self.kind.starts_with(SIGNAL_PREFIX)
    }

    /// Whether the command is mutating, hence idempotency-recorded (§7.3).
    #[must_use]
    pub fn is_mutating(&self) -> bool {
        is_mutating(&self.kind)
    }

    /// SHA3-256 of the body JSON text as received (§7.3).
    #[must_use]
    pub fn body_hash(&self) -> BodyHash {
        BodyHash::of(&self.body)
    }
}
