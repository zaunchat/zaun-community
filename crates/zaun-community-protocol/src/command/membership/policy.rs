//! `admission.policy.get` and `admission.policy.update` (specification §8.9).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bits::Permissions;
use crate::command::object::{
    AdmissionPolicy, InviteCreation, JoinRate, PolicyLevel, PolicySummary,
};
use crate::json::Patch;

/// `admission.policy.get` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PolicyGet {}

/// `admission.policy.get` response: `policy` (full, `MANAGE_SAFETY`) or `summary`.
///
/// SPEC: written "`policy` (full) or `summary`"; read as an object with exactly one of the
/// two keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyResponse {
    /// The full policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<AdmissionPolicy>,
    /// The public summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<PolicySummary>,
}

/// `admission.policy.update` (§8.9): any policy field. Every field is non-nullable.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PolicyUpdate {
    /// A preset (fills the other fields) or `custom`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub level: Patch<PolicyLevel>,
    /// Joins start `pending`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub requires_approval: Patch<bool>,
    /// s.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub waiting_period_s: Patch<u64>,
    /// s.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub probation_period_s: Patch<u64>,
    /// Messages or reactions during probation.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub probation_activity_min: Patch<u32>,
    /// Known bits; never `VIEW_CHANNEL`/`READ_MESSAGE_HISTORY`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub newcomer_restrictions: Patch<Permissions>,
    /// Aggregate admission rate.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub join_rate: Patch<JoinRate>,
    /// 1 s – 30 days.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub pending_expiry_s: Patch<u64>,
    /// Who may create invitations.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub invite_creation: Patch<InviteCreation>,
    /// Reserved (§8.11); MUST be empty in v1.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub verification: Patch<Vec<Value>>,
}

/// `admission.policy.update` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyUpdated {
    /// The policy now in force.
    pub policy: AdmissionPolicy,
}
