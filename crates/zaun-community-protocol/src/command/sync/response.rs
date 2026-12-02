//! Responses of the synchronization commands (§10.1–§10.3). Events inside them are full event
//! envelopes, kept raw for the `envelope` module.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

use super::PageCursor;
use crate::command::object::{
    Channel, ChannelFloor, ChannelHead, CommunityProfile, Member, Resync, Role,
};
use crate::ids::ChannelId;
use crate::json::SignedJson;

/// `sync.snapshot` response (§10.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotPage {
    /// The member stream position the page was read at.
    pub as_of_member_seq: u64,
    /// The items of the requested part.
    pub items: Vec<SnapshotItem>,
    /// The `after` of the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<PageCursor>,
}

/// One snapshot item; the variant follows the requested part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SnapshotItem {
    /// `part: "channels"`.
    Channel(Box<Channel>),
    /// `part: "roles"`.
    Role(Role),
    /// `part: "community"`.
    Community(Box<CommunitySnapshot>),
}

/// The single item of `part: "community"` (§10.1).
///
/// SPEC: the item's field names are not given ("profile, descriptor, delegation, the
/// member's own member object"); `profile`, `descriptor`, `delegation`, `member` are used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunitySnapshot {
    /// Host-managed profile.
    pub profile: CommunityProfile,
    /// Signed descriptor; absent when it is the one the session's welcome gave or confirmed
    /// (§6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<SignedJson>,
    /// Signed delegation; absent with the descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// The member's own member object.
    pub member: Member,
}

/// `sync.events` response (§10.2), also the `member` part of `sync.resume`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventsPage {
    /// Event envelopes in sequence order.
    pub events: Vec<Box<RawValue>>,
    /// More events follow.
    pub has_more: bool,
    /// Channel stream only: the member's floor (§10.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<u64>,
}

/// One channel of `sync.resume.channels`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelEvents {
    /// The channel.
    pub channel_id: ChannelId,
    /// Event envelopes in sequence order (≤ 50).
    pub events: Vec<Box<RawValue>>,
    /// Continue with `sync.events`.
    pub has_more: bool,
}

/// `sync.resume` response (§10.3).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Resumed {
    /// Member-stream events; absent or `null` when replaced by a `resync` entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<EventsPage>,
    /// Per listed channel.
    #[serde(default)]
    pub channels: Vec<ChannelEvents>,
    /// Streams whose cursor is older than retention.
    #[serde(default)]
    pub resync: Vec<Resync>,
    /// Listed channels the member can no longer view.
    #[serde(default)]
    pub hidden: Vec<ChannelId>,
    /// Viewable channels the client did not list.
    #[serde(default)]
    pub new: Vec<ChannelHead>,
    /// Floors of listed channels.
    #[serde(default)]
    pub floors: Vec<ChannelFloor>,
    /// Appendix A only (experimental); empty otherwise. Kept raw.
    #[serde(default)]
    pub chain_heads: Vec<Value>,
}
