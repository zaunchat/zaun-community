//! The admission policy as the wire sees it (specification §8.9): the `admission_policy` row,
//! `probation_activity_min` from its `policy` JSON, presets and the public summary.

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::{AdmissionPolicy, JoinRate, PolicyLevel};
use zaun_community_protocol::command::object::{InviteCreation, PolicySummary};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::signed::{
    AdmissionMode, AdmissionSummary, CommunityDescriptor, SignedObject, VerificationLevel,
};

use crate::repo::admission::{self, PolicyRecord};
use crate::repo::communities;
use crate::service::membership::mbr_sql::int;
use crate::service::{ServiceError, defaults};
use crate::tick::default_activity;

fn level_of(preset: &str) -> PolicyLevel {
    match preset {
        "none" => PolicyLevel::None,
        "low" => PolicyLevel::Low,
        "medium" => PolicyLevel::Medium,
        "high" => PolicyLevel::High,
        "highest" => PolicyLevel::Highest,
        _ => PolicyLevel::Custom,
    }
}

const fn preset_text(level: PolicyLevel) -> &'static str {
    match level {
        PolicyLevel::None => "none",
        PolicyLevel::Low => "low",
        PolicyLevel::Medium => "medium",
        PolicyLevel::High => "high",
        PolicyLevel::Highest => "highest",
        PolicyLevel::Custom => "custom",
    }
}

/// The full policy of a preset level (`None` for `custom`).
#[must_use]
pub(super) fn preset(level: PolicyLevel) -> Option<AdmissionPolicy> {
    let v = match level {
        PolicyLevel::None => VerificationLevel::None,
        PolicyLevel::Low => VerificationLevel::Low,
        PolicyLevel::Medium => VerificationLevel::Medium,
        PolicyLevel::High => VerificationLevel::High,
        PolicyLevel::Highest => VerificationLevel::Highest,
        PolicyLevel::Custom => return None,
    };
    let rec = defaults::policy(AdmissionSummary {
        mode: AdmissionMode::InvitationOnly,
        level: v,
    });
    Some(wire(&rec, default_activity(preset_text(level))))
}

/// The wire form of a stored policy.
#[must_use]
pub(super) fn wire(rec: &PolicyRecord, activity: u32) -> AdmissionPolicy {
    AdmissionPolicy {
        level: level_of(&rec.preset),
        requires_approval: rec.requires_approval,
        waiting_period_s: rec.waiting_period_s,
        probation_period_s: rec.probation_period_s,
        probation_activity_min: activity,
        newcomer_restrictions: rec.newcomer_restrictions,
        join_rate: JoinRate {
            per_hour: rec.joins_per_hour,
        },
        pending_expiry_s: rec.pending_ttl_s,
        invite_creation: rec.invite_creation,
        verification: Vec::new(),
    }
}

/// The full policy of `c`.
///
/// # Errors
/// `INTERNAL` when the community has no policy row.
pub(in crate::service) fn load(
    tx: &Connection,
    c: CommunityId,
) -> Result<AdmissionPolicy, ServiceError> {
    let rec = admission::get(tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    let json: String = tx.query_row(
        "SELECT policy FROM admission_policy WHERE community_id = ?1",
        [c.as_bytes()],
        |row| row.get(0),
    )?;
    let stored = serde_json::from_str::<serde_json::Value>(&json)?
        .get("probation_activity_min")
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    Ok(wire(&rec, stored.unwrap_or(default_activity(&rec.preset))))
}

/// Writes `p` as the policy of `c` (a new revision).
///
/// # Errors
/// SQLite errors.
pub(super) fn save(
    tx: &Connection,
    c: CommunityId,
    p: &AdmissionPolicy,
    by: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    let creation = match p.invite_creation {
        InviteCreation::Permission => "permission",
        InviteCreation::Active => "active",
        InviteCreation::Moderators => "moderators",
    };
    tx.execute(
        "UPDATE admission_policy SET rev = rev + 1, preset = ?2, requires_approval = ?3, \
         waiting_period_s = ?4, probation_period_s = ?5, newcomer_restrictions = ?6, \
         invite_creation = ?7, joins_per_hour = ?8, pending_ttl_s = ?9, \
         policy = json_set(policy, '$.probation_activity_min', ?10), updated_at = ?11, \
         updated_by = ?12 WHERE community_id = ?1",
        params![
            c.as_bytes(),
            preset_text(p.level),
            p.requires_approval,
            int(p.waiting_period_s)?,
            int(p.probation_period_s)?,
            p.newcomer_restrictions.to_i64(),
            creation,
            p.join_rate.per_hour,
            int(p.pending_expiry_s)?,
            p.probation_activity_min,
            int(now)?,
            by.as_bytes(),
        ],
    )?;
    Ok(())
}

/// Whether `c` has open admission: the descriptor's `admission_summary.mode` is not
/// `invitation only` (§8.9). A community that cannot be read is closed.
///
/// # Errors
/// SQLite errors.
pub(super) fn open(tx: &Connection, c: CommunityId) -> rusqlite::Result<bool> {
    let Some(rec) = communities::get(tx, c)? else {
        return Ok(false);
    };
    Ok(CommunityDescriptor::decode_unverified(&rec.descriptor)
        .is_ok_and(|d| d.admission_summary.mode != AdmissionMode::InvitationOnly))
}

/// The public summary of `p` (§8.9); `open` reports open admission.
#[must_use]
pub(super) const fn summary(p: &AdmissionPolicy, open: bool) -> PolicySummary {
    PolicySummary {
        level: p.level,
        requires_approval: p.requires_approval,
        invite_creation: p.invite_creation,
        open,
    }
}
