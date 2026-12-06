//! Lockdown expiry and moderation retention (specification §8.10, `schema.md` "Retention and
//! eviction"): [`moderation_tick`] for the host timer, [`end_if_due`] also run by the
//! lockdown handlers so an expired row never blocks a new one.

use rusqlite::Connection;
use zaun_community_protocol::ids::{AuditId, CommunityId};

use crate::repo::audit::{self, AuditRecord};
use crate::repo::moderation::{
    lockdown_expiry as mod_lockdown_ops, lockdowns as mod_lockdowns,
    report_status as mod_report_ops,
};
use crate::service::ServiceError;
use crate::service::moderation::lock_view::announce;

/// One day, ms.
const DAY_MS: u64 = 24 * 3_600_000;
/// Report retention after resolution.
// SPEC: specification §8.10 and governance §12 say 180 days after resolution; schema.md says
// `limits.report_retention` defaults to 90 days. The specification wins. There is no
// per-community setting yet.
const REPORT_RETENTION_MS: u64 = 180 * DAY_MS;
/// Ended lockdowns are kept for the audit retention (`schema.md`, default 180 days).
const LOCKDOWN_RETENTION_MS: u64 = 180 * DAY_MS;

/// Ends `c`'s open lockdown if it expired by `now`: sets `ended_at` to its expiry, writes the
/// `lockdown.expire` audit entry and announces the inactive form to every member. Returns
/// whether one ended.
///
/// # Errors
/// SQLite, RNG or serialisation errors (`INTERNAL`).
pub(super) fn end_if_due(tx: &Connection, c: CommunityId, now: u64) -> Result<bool, ServiceError> {
    let Some(row) = mod_lockdowns::open(tx, c)? else {
        return Ok(false);
    };
    if row.expires_at > now {
        return Ok(false);
    }
    mod_lockdown_ops::end(tx, c, row.id, row.expires_at, None)?;
    // The host itself ends it (§8.8: `actor_id` null); `ended_by` also stays NULL on the
    // lockdown row, which marks expiry.
    let rec = AuditRecord {
        audit_id: AuditId::random()?,
        actor: None,
        action: "lockdown.expire",
        target_kind: "lockdown",
        target_id: Some(row.id.as_bytes().to_vec()),
        channel_id: None,
        reason: None,
        changes: serde_json::json!({ "active": [true, false] }).to_string(),
    };
    audit::insert(tx, c, &rec, now)?;
    announce(tx, c, now, None, None)?;
    Ok(true)
}

/// The moderation timer, run inside one transaction: ends every expired lockdown (audited,
/// with `moderation.lockdown.updated` in the inactive public form to every member), deletes
/// ended lockdowns and resolved reports (with their evidence) past retention. Returns the
/// number of lockdowns ended plus rows deleted. The events are durable outbox rows; the
/// distributor run after the tick delivers them.
///
/// # Errors
/// SQLite, RNG or serialisation errors.
pub(crate) fn moderation_tick(tx: &Connection, now: u64) -> Result<usize, ServiceError> {
    let mut n = 0;
    for c in mod_lockdown_ops::due(tx, now)? {
        if end_if_due(tx, c, now)? {
            n += 1;
        }
    }
    n += mod_lockdown_ops::purge(tx, now.saturating_sub(LOCKDOWN_RETENTION_MS))?;
    n += mod_report_ops::purge(tx, now.saturating_sub(REPORT_RETENTION_MS))?;
    Ok(n)
}
