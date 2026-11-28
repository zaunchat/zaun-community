//! Member-stream structure events (§9.2, §9.3).

use serde::{Deserialize, Serialize};

use crate::command::object::{Channel, ChannelPosition, RolePosition};
use crate::ids::{ChannelId, RoleId};
use crate::json::SignedJson;

/// `community.descriptor_updated`: signed `descriptor` and `delegation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescriptorUpdated {
    /// The new signed descriptor; verify before use.
    pub descriptor: SignedJson,
    /// The signed delegation it references.
    pub delegation: SignedJson,
}

/// `channel.created`: the channel object plus `reason?: "access_gained"` (§9.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelCreated {
    /// The channel.
    #[serde(flatten)]
    pub channel: Channel,
    /// Set when the channel became visible rather than created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<VisibilityReason>,
}

/// `channel.deleted`: `{channel_id, reason?: "access_lost"}` (§9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelDeleted {
    /// The channel.
    pub channel_id: ChannelId,
    /// Set when the channel became invisible rather than deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<VisibilityReason>,
}

/// A visibility change (§9.3). SPEC: a plain string (`"access_gained"`), as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityReason {
    /// The member can now view the channel.
    AccessGained,
    /// The member can no longer view the channel.
    AccessLost,
}

/// `channel.reordered`: `positions` (only channels the member can see).
///
/// SPEC: the entry shape is not given; the `channel.reorder` entry is reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelsReordered {
    /// New positions and parents.
    pub positions: Vec<ChannelPosition>,
}

/// `role.deleted`: `{role_id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleDeleted {
    /// The role.
    pub role_id: RoleId,
}

/// `role.reordered`: `positions`. SPEC: the `role.reorder` entry is reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesReordered {
    /// New positions.
    pub positions: Vec<RolePosition>,
}
