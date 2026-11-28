//! Streams and cursors (specification §9.1, §10).

use serde::{Deserialize, Serialize};

use crate::ids::ChannelId;

/// An event stream (§9.1). SPEC: a plain string, as in the §7.4 `stream` field and the
/// §10.3 example (`"stream": "channel"`), not `{t}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// Per channel, `channel_seq`.
    Channel,
    /// Per member, `member_seq`.
    Member,
    /// Not sequenced, not recoverable.
    Live,
}

impl Stream {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Member => "member",
            Self::Live => "live",
        }
    }
}

/// The cursors a binding command returns (`community.create`, `invite.redeem`,
/// `membership.request`).
///
/// SPEC: `cursors` is never defined. §10 says a client holds one `member_seq` and one
/// `channel_seq` per visible channel; the `sync.ack` shape `{member, channels: [{channel_id,
/// seq}]}` is reused.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Cursors {
    /// `member_seq`.
    pub member: u64,
    /// One `channel_seq` per channel.
    #[serde(default)]
    pub channels: Vec<ChannelCursor>,
}

/// `{channel_id, seq}` (`sync.ack`, §10.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCursor {
    /// The channel.
    pub channel_id: ChannelId,
    /// A `channel_seq`.
    pub seq: u64,
}

/// `{channel_id, after}` (`sync.resume`, §10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAfter {
    /// The channel.
    pub channel_id: ChannelId,
    /// The client's cursor.
    pub after: u64,
}

/// `{channel_id, head_seq, floor}` (`sync.resume.new`, §10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelHead {
    /// A channel the client did not list but can now view.
    pub channel_id: ChannelId,
    /// Its latest `channel_seq`.
    pub head_seq: u64,
    /// The member's floor in it.
    pub floor: u64,
}

/// `{channel_id, floor}` (`sync.resume.floors`, §10.3, §10.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelFloor {
    /// The channel.
    pub channel_id: ChannelId,
    /// Events at or below it are not readable.
    pub floor: u64,
}

/// `{stream, channel_id?}` of `sync.resume.resync` and `RESYNC_REQUIRED` (§10.2, §10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resync {
    /// The stream to rebuild.
    pub stream: Stream,
    /// For a channel stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}
