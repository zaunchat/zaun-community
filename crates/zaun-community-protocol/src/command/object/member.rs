//! The member object and ban records (specification §8.3).

use serde::{Deserialize, Serialize};

use crate::ids::{BanId, BotId, ChannelId, InviteId, MemberId, RoleId};
use crate::model::MembershipState;

/// A member as visible to the viewer (§8.3). Optional fields depend on the viewer's
/// permissions; the host filters them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Host-assigned id.
    pub member_id: MemberId,
    /// 1–32 scalars.
    pub display_name: String,
    /// Assigned roles; `@everyone` is implicit and never listed.
    pub role_ids: Vec<RoleId>,
    /// Admission time, ms.
    pub joined_at: u64,
    /// Only for `TIMEOUT_MEMBERS` viewers and the member itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_until: Option<u64>,
    /// Only for the member itself and `APPROVE_MEMBERS`/`KICK_MEMBERS` viewers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<MembershipState>,
    /// Only for `APPROVE_MEMBERS` viewers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<Admission>,
    /// The membership request note: `membership.pending` and `membership.requested` only.
    ///
    /// SPEC: §8.9/§9.2 say the member object comes "with `admission` and `note`" without
    /// placing `note`; it is modelled as a member field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Present only for bots (§8.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<BotId>,
    /// The custom status text (`member.status.set`), until it expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_text: Option<String>,
    /// The custom status emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_emoji: Option<String>,
    /// When the host clears the custom status, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_expires_at: Option<u64>,
    /// Only in what the host sends a bot: the voice channel the member is connected to, when
    /// the bot can see that channel (so `/play` can join the caller).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_channel_id: Option<ChannelId>,
}

/// How a member was admitted (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission {
    /// `"invite"` or `"request"`.
    pub via: AdmissionVia,
    /// The invitation redeemed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<InviteId>,
    /// The sponsoring member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsored_by: Option<MemberId>,
    /// The approving moderator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<MemberId>,
}

/// `admission.via` (§8.3). SPEC: a plain string (`"invite" | "request"`), not `{t}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionVia {
    /// `invite.redeem`.
    Invite,
    /// `membership.request`.
    Request,
}

/// One entry of `member.bans` (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ban {
    /// The ban record.
    pub ban_id: BanId,
    /// The banned member's display name at ban time.
    pub display_name: String,
    /// The moderator's reason, if given.
    pub reason: Option<String>,
    /// The banning moderator.
    pub actor_id: MemberId,
    /// Ban time, ms.
    pub at: u64,
}
