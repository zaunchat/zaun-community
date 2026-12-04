//! The role object (specification §8.4, permissions §2.1).

use serde::{Deserialize, Serialize};

use crate::bits::Permissions;
use crate::ids::RoleId;

pub use crate::limits::COLOR_MAX;

/// A role (§8.4). Visible to every member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    /// Host-assigned id; all-zero for `@everyone`.
    pub role_id: RoleId,
    /// 1–100 scalars.
    pub name: String,
    /// RGB `0x000000`–`0xFFFFFF`, or none.
    pub color: Option<u32>,
    /// Shown separately in member lists.
    pub hoist: bool,
    /// May be mentioned by anyone.
    pub mentionable: bool,
    /// 0 for `@everyone`; 1..n otherwise, higher = more authority.
    pub position: u32,
    /// Granted bits; unknown bits are preserved (permissions §1.2).
    pub permissions: Permissions,
    /// Only on a bot's managed role (§8.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_by: Option<crate::ids::BotId>,
}

/// One entry of `role.reorder` and `role.reordered` (§8.4, §9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolePosition {
    /// The role moved.
    pub role_id: RoleId,
    /// Its new position (≥ 1).
    pub position: u32,
}
