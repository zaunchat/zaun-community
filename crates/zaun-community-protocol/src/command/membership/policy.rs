//! `admission.policy.get` and `admission.policy.update` (specification §8.9).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bits::Permissions;
use crate::command::object::{
    AdmissionPolicy, InviteCreation, JoinRate, PolicyLevel, PolicySummary, admission_mask,
};
use crate::command::{BodyError, Validate, check};
use crate::json::Patch;
use crate::limits::PENDING_EXPIRY_MAX_MS;

impl Validate for PolicyGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for PolicyUpdate {
    /// SPEC: "any policy field" is read as "at least one". A non-empty `verification` is
    /// `UNSUPPORTED_FEATURE` (reserved, §8.11). Durations and counts have no stated bounds
    /// except `pending_expiry_s` (≤ 30 days, §12); the others must be below 2^53.
    fn validate(&self) -> Result<(), BodyError> {
        let p = self;
        let untouched = p.level.is_keep()
            && p.requires_approval.is_keep()
            && p.waiting_period_s.is_keep()
            && p.probation_period_s.is_keep()
            && p.probation_activity_min.is_keep()
            && p.newcomer_restrictions.is_keep()
            && p.join_rate.is_keep()
            && p.pending_expiry_s.is_keep()
            && p.invite_creation.is_keep()
            && p.verification.is_keep();
        if untouched {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("level", &p.level)?;
        check::not_null("requires_approval", &p.requires_approval)?;
        check::not_null("waiting_period_s", &p.waiting_period_s)?;
        check::not_null("probation_period_s", &p.probation_period_s)?;
        check::not_null("probation_activity_min", &p.probation_activity_min)?;
        check::not_null("newcomer_restrictions", &p.newcomer_restrictions)?;
        check::not_null("join_rate", &p.join_rate)?;
        check::not_null("pending_expiry_s", &p.pending_expiry_s)?;
        check::not_null("invite_creation", &p.invite_creation)?;
        check::not_null("verification", &p.verification)?;
        if let Some(s) = check::set(&p.waiting_period_s) {
            check::json_safe("waiting_period_s", *s)?;
        }
        if let Some(s) = check::set(&p.probation_period_s) {
            check::json_safe("probation_period_s", *s)?;
        }
        if let Some(s) = check::set(&p.pending_expiry_s) {
            check::range("pending_expiry_s", *s, 1, PENDING_EXPIRY_MAX_MS / 1000)?;
        }
        if let Some(mask) = check::set(&p.newcomer_restrictions) {
            admission_mask("newcomer_restrictions", *mask)?;
        }
        match check::set(&p.verification) {
            Some(v) if !v.is_empty() => Err(BodyError::unsupported("verification")),
            _ => Ok(()),
        }
    }
}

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
