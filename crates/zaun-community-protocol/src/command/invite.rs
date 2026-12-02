//! Invitation commands (specification §8.6, permissions §4.7).

mod validate;

use serde::{Deserialize, Serialize};

use super::check;
use super::object::{
    AdmissionOverrides, Cursors, InviteLink, InviteSummary, InviteUse, NewProfile,
};
use crate::ids::{ChannelId, CommunityId, InviteId, InviteSecret, MemberId, RoleId};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::model::MembershipState;

/// `invite.create` (§8.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// The channel the invitation opens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// 0 = unlimited, else ≤ 100 000.
    pub max_uses: u32,
    /// Lifetime in seconds (1–2 592 000); `null` = never. Required.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub expires_in_s: Option<u64>,
    /// Roles applied when the member leaves `pending`; never `@everyone`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_role_ids: Option<Vec<RoleId>>,
    /// Joins through it start `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_approval: Option<bool>,
    /// Skip the approval queue (needs `APPROVE_MEMBERS`); conflicts with `requires_approval`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_approved: Option<bool>,
    /// Record the actor as sponsor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsored: Option<bool>,
    /// Stricter-only admission settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission_overrides: Option<AdmissionOverrides>,
}

/// `invite.create` response. `link` embeds the secret and is shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// Public handle.
    pub invite_id: InviteId,
    /// `zaun://join/…`; redacted in `Debug`.
    pub link: InviteLink,
    /// Expiry, ms; none = never.
    pub expires_at: Option<u64>,
    /// 0 = unlimited.
    pub max_uses: u32,
}

/// `invite.redeem` (§8.6). Unbound; the envelope's `community_id` names the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redeem {
    /// The secret from the link; redacted in `Debug`.
    pub invite_secret: InviteSecret,
    /// The joining member's key.
    pub member_public_key: PublicKey,
    /// Signed `MemberKeyRegistration`, purpose 2.
    pub registration: SignedJson,
    /// The joining member's display profile.
    pub profile: NewProfile,
}

/// `invite.redeem` and `membership.request` response (§8.6, §8.9: the same shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admitted {
    /// The community the member joined or requested to join.
    pub community_id: CommunityId,
    /// The new member id.
    pub member_id: MemberId,
    /// `pending`, `probation` or `active`.
    pub state: MembershipState,
    /// Signed descriptor; absent when it is the one the session's welcome gave or confirmed
    /// (§6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<SignedJson>,
    /// Signed delegation; absent with the descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// Initial cursors.
    pub cursors: Cursors,
}

/// `invite.revoke` (§8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoke {
    /// The invitation.
    pub invite_id: InviteId,
}

/// `invite.list` (§8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<InviteId>,
    /// 1–100.
    pub limit: u32,
}

/// `invite.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// All invitations (`MANAGE_INVITES`) or the caller's own.
    pub invites: Vec<InviteSummary>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<InviteId>,
}

/// `invite.uses` (§8.6). Page size 1–100 (§12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uses {
    /// The invitation.
    pub invite_id: InviteId,
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–100.
    pub limit: u32,
}

/// `invite.uses` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsePage {
    /// Members admitted through the invitation.
    pub members: Vec<InviteUse>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}
