//! The admission policy and its public summary (specification §8.9, governance §4).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bits::Permissions;
use crate::command::{BodyError, check};

/// The full admission policy (§8.9). Visible to `MANAGE_SAFETY` holders.
///
/// SPEC: governance §4 lists different fields (`admission: open|invite_only`, `max_pending`)
/// and different `invite_creation` values; §8.9 is followed. §8.9 says membership requests
/// need "open admission" but the full policy has no field saying so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionPolicy {
    /// The preset, or `custom` once a field is edited.
    pub level: PolicyLevel,
    /// Joins start `pending`.
    pub requires_approval: bool,
    /// Delay before the first message, reaction or invitation, s.
    pub waiting_period_s: u64,
    /// Time in `probation` before automatic promotion, s (0 = none).
    pub probation_period_s: u64,
    /// Messages or reactions required during probation.
    pub probation_activity_min: u32,
    /// Bits removed during probation; never `VIEW_CHANNEL`/`READ_MESSAGE_HISTORY`.
    pub newcomer_restrictions: Permissions,
    /// Aggregate admission rate.
    pub join_rate: JoinRate,
    /// Pending requests expire after this, s (≤ 30 days).
    pub pending_expiry_s: u64,
    /// Who may create invitations.
    pub invite_creation: InviteCreation,
    /// Reserved (§8.11); MUST be empty in v1.
    pub verification: Vec<Value>,
}

/// The public summary (§8.9): `{level, requires_approval, invite_creation, open}`. Hosts
/// MUST send `open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySummary {
    /// The preset.
    pub level: PolicyLevel,
    /// Joins start `pending`.
    pub requires_approval: bool,
    /// Who may create invitations.
    pub invite_creation: InviteCreation,
    /// Whether the community accepts `membership.request` (open admission, §8.9).
    pub open: bool,
}

/// The full policy or the public summary, by the viewer's permissions
/// (`admission.policy.updated` body, §9.2). The full form is tried first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PolicyView {
    /// For `MANAGE_SAFETY` holders.
    Full(AdmissionPolicy),
    /// For everyone else.
    Summary(PolicySummary),
}

/// `level` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum PolicyLevel {
    /// No friction beyond infrastructure limits.
    None,
    /// Low.
    Low,
    /// Medium (public default).
    Medium,
    /// High.
    High,
    /// Highest.
    Highest,
    /// Edited fields.
    Custom,
}

/// `invite_creation` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum InviteCreation {
    /// Anyone with `CREATE_INVITE`.
    Permission,
    /// Active members with `CREATE_INVITE`.
    Active,
    /// Only members with `MANAGE_INVITES`.
    Moderators,
}

/// `join_rate: {per_hour}` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRate {
    /// Admissions per hour for the community.
    pub per_hour: u32,
}

/// Known bits only, and never `VIEW_CHANNEL`/`READ_MESSAGE_HISTORY` (permissions §3.3).
pub(crate) fn check_newcomer_mask(field: &str, mask: Permissions) -> Result<(), BodyError> {
    check::known_bits(field, mask)?;
    if mask.intersects(Permissions::VIEW_CHANNEL.union(Permissions::READ_MESSAGE_HISTORY)) {
        return Err(BodyError::bad(
            field,
            "newcomer restrictions may not hide channels or history",
        ));
    }
    Ok(())
}
