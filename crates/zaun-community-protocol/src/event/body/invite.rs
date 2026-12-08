//! Invitation events (§9.2), to holders of `MANAGE_INVITES`.

use crate::prelude::*;

use crate::ids::InviteId;

/// `invite.created`: `{invite_id, channel_id?, max_uses?, expires_at?}`, never the link
/// (the envelope's `actor_id` is the creator).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteCreated {
    /// The invitation.
    pub invite_id: InviteId,
    /// The channel it lands in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// Most uses; absent for unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_uses: Option<u32>,
    /// Expiry, ms; absent for never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

/// `invite.used`: `{invite_id, member_id}`: a member was admitted, or asked to be, through
/// the invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteUsed {
    /// The invitation.
    pub invite_id: InviteId,
    /// The member who redeemed it.
    pub member_id: MemberId,
}
