//! Membership and admission commands (specification §8.9, §6.4).

mod policy;
mod validate;

pub use policy::{PolicyGet, PolicyResponse, PolicyUpdate, PolicyUpdated};

use serde::{Deserialize, Serialize};

use super::object::{Member, NewProfile};
use crate::ids::MemberId;
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// `membership.request` (§8.9). Unbound; responds with [`super::invite::Admitted`]. The
/// target community is the envelope's `community_id`, as for `invite.redeem` (§7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The requesting member's key.
    pub member_public_key: PublicKey,
    /// Signed `MemberKeyRegistration`, purpose 3.
    pub registration: SignedJson,
    /// The requesting member's display profile.
    pub profile: NewProfile,
    /// ≤ 500 scalars, shown to approvers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `membership.approve` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approve {
    /// A `pending` or `probation` member.
    pub member_id: MemberId,
    /// From `pending` straight to `active`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_probation: Option<bool>,
}

/// `membership.reject` (§8.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reject {
    /// A `pending` member.
    pub member_id: MemberId,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// 0–2 592 000 (30 days): for this long the rejected member key can neither request
    /// membership nor redeem an invitation here (`ADMISSION_CLOSED`). Default
    /// [`REJECT_COOLDOWN_DEFAULT_S`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_s: Option<u64>,
}

/// `membership.reject`'s `cooldown_s` when absent: one day.
pub const REJECT_COOLDOWN_DEFAULT_S: u64 = 86_400;
/// The longest `membership.reject` `cooldown_s`: 30 days.
pub const REJECT_COOLDOWN_MAX_S: u64 = 2_592_000;

impl Reject {
    /// The cooldown in ms: `cooldown_s`, or the default.
    #[must_use]
    pub fn cooldown_ms(&self) -> u64 {
        self.cooldown_s
            .unwrap_or(REJECT_COOLDOWN_DEFAULT_S)
            .saturating_mul(1000)
    }
}

/// `membership.suspend` (§8.9). `until` is absolute; the 90-day bound is checked by
/// [`Command::validate_at`](super::Command::validate_at).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suspend {
    /// A `probation` or `active` member.
    pub member_id: MemberId,
    /// End of the suspension, ms; absent or `null` = until restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `membership.restore` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    /// A `suspended` member.
    pub member_id: MemberId,
}

/// `membership.pending` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–100.
    pub limit: u32,
}

/// `membership.pending` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPage {
    /// Pending members with `note` and `admission`.
    pub members: Vec<Member>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}
