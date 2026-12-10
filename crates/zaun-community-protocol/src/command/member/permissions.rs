//! `member.permissions` (§8.3).

use crate::prelude::*;

/// `member.permissions` (§8.3): a member's effective permissions, community-wide or in one
/// channel, exactly as the host checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PermissionsOf {
    /// The member; absent = the actor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
    /// The channel; absent = community-wide (`cp`). The envelope's `channel_id` is not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}

impl Validate for PermissionsOf {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `member.permissions` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberPermissions {
    /// The effective permissions (canonical decimal string).
    pub permissions: Permissions,
}
