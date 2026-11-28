//! Emergency lockdown (specification §8.10, governance §9).

use serde::{Deserialize, Serialize};

use crate::ids::{LockdownId, MemberId};

/// The full lockdown record (§8.10), for `MANAGE_SAFETY` holders: `{ lockdown_id,
/// restrictions, forced_slowmode_s?, newcomer_window_s?, expires_at, reason?, actor_id }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lockdown {
    /// Host-assigned id.
    pub lockdown_id: LockdownId,
    /// Active restrictions (≥ 1).
    pub restrictions: Vec<Restriction>,
    /// Forced minimum slowmode on every channel, s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced_slowmode_s: Option<u32>,
    /// Window for `restrict_newcomers`, s; present only with that restriction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newcomer_window_s: Option<u64>,
    /// Expiry, ms.
    pub expires_at: u64,
    /// The moderator's reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The enabling moderator.
    pub actor_id: MemberId,
}

/// The public form (§8.10), for members without `MANAGE_SAFETY`: `{active,
/// restrictions_affecting_you, expires_at}`. With no active lockdown (disabled or expired) it
/// is `{active: false, restrictions_affecting_you: [], expires_at: null}`, sent to every
/// member by `moderation.lockdown.updated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockdownPublic {
    /// Whether a lockdown is active.
    pub active: bool,
    /// The restrictions that apply to the viewer.
    pub restrictions_affecting_you: Vec<Restriction>,
    /// Expiry, ms; `null` when inactive.
    pub expires_at: Option<u64>,
}

/// A lockdown as the viewer may see it. The full form is tried first. On disable or expiry,
/// `moderation.lockdown.updated` carries the inactive public form to every member,
/// `MANAGE_SAFETY` holders included (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LockdownView {
    /// For `MANAGE_SAFETY` holders.
    Full(Lockdown),
    /// For everyone else.
    Public(LockdownPublic),
}

/// One lockdown restriction (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum Restriction {
    /// No new memberships.
    PauseJoins,
    /// `invite.redeem` refused.
    DisableInviteRedeem,
    /// `invite.create` refused.
    DisableInviteCreate,
    /// Every join starts `pending`.
    RequireApproval,
    /// The newcomer mask applies to members admitted within `newcomer_window_s`.
    RestrictNewcomers,
    /// No attachments.
    DisableAttachments,
    /// No links in content.
    DisableLinks,
    /// No mass mentions.
    DisableMassMentions,
    /// No voice.
    RestrictVoice,
    /// Expensive operations blocked.
    RestrictExpensive,
}
