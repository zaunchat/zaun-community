//! Synchronization commands (specification §10.1–§10.3, §10.5).

mod response;
mod validate;

pub use response::{
    ChannelEvents, CommunitySnapshot, EventsPage, Resumed, SnapshotItem, SnapshotPage,
};

use std::fmt;

use serde::{Deserialize, Serialize};

use super::object::{ChannelAfter, ChannelCursor, Stream};
use crate::ids::ChannelId;

/// `sync.snapshot` (§10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Which part.
    pub part: SnapshotPart,
    /// Page start: the last role or channel id of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<PageCursor>,
    /// 1–100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `part` (§10.1). SPEC: a plain string, as in the §10.1 request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotPart {
    /// Profile, descriptor, delegation and the member's own member object.
    Community,
    /// Role objects.
    Roles,
    /// Visible channel objects with `head_seq`.
    Channels,
}

/// A snapshot page cursor: a 16-byte role or channel id (§10.1 `after?: id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageCursor(pub [u8; 16]);

impl fmt::Debug for PageCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PageCursor({})", crate::b64::encode(&self.0))
    }
}

impl Serialize for PageCursor {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::b64::encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for PageCursor {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        crate::b64::decode_array(&text)
            .map(Self)
            .map_err(|_| serde::de::Error::custom("invalid id"))
    }
}

/// `sync.events` (§10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Events {
    /// `member` or `channel` (never `live`).
    pub stream: Stream,
    /// Required for the channel stream, absent for the member stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The client's cursor.
    pub after: u64,
    /// 1–200.
    pub limit: u32,
}

/// `sync.resume` (§10.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// The member-stream cursor.
    pub member_after: u64,
    /// ≤ 100 channel cursors, each channel once.
    pub channels: Vec<ChannelAfter>,
}

/// `sync.ack` (§10.5): the highest contiguous sequence applied per stream. Not
/// idempotency-recorded; lower values are ignored by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    /// `member_seq`.
    pub member: u64,
    /// ≤ 100 channel cursors, each channel once.
    pub channels: Vec<ChannelCursor>,
}
