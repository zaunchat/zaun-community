//! One membership timer item, inside its own transaction.

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState as S;

use crate::repo::{connections, members};
use crate::service::{END_GRACE_MS, ServiceError};
use crate::tick::mbr_timers::mbr_defaults::default_activity;
use crate::tick::mbr_timers::mbr_timer_notify::{host_audit, notify};

/// A probation that ended without enough activity is checked again after this long.
const RECHECK_MS: u64 = 10 * 60_000;

fn int(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// `probation` → `active` once `probation_until` passed and the member made at least
/// `probation_activity_min` messages or reactions since its probation started.
pub(super) fn end_probation(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> Result<(), ServiceError> {
    let Some(rec) = members::get(tx, c, m)? else {
        return Ok(());
    };
    if rec.state != S::Probation || rec.probation_until.is_some_and(|u| u > now) {
        return Ok(());
    }
    let start = rec
        .approved_at
        .or(rec.joined_at)
        .unwrap_or(rec.requested_at);
    let (preset, policy): (String, String) = tx.query_row(
        "SELECT preset, policy FROM admission_policy WHERE community_id = ?1",
        [c.as_bytes()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let min = serde_json::from_str::<Value>(&policy)?
        .get("probation_activity_min")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| u64::from(default_activity(&preset)))
        // An invitation may have asked for more (§8.6).
        .max(u64::from(rec.admission.activity_min.unwrap_or(0)));
    let done: u64 = tx.query_row(
        "SELECT (SELECT count(*) FROM messages WHERE community_id = ?1 AND author_member_id = ?2 \
         AND created_at >= ?3) + (SELECT count(*) FROM reactions WHERE community_id = ?1 \
         AND member_id = ?2 AND created_at >= ?3)",
        params![c.as_bytes(), m.as_bytes(), int(start)],
        |row| row.get::<_, i64>(0).map(|n| u64::try_from(n).unwrap_or(0)),
    )?;
    if done < min {
        // SPEC: inactive time alone never promotes (ADR-0016 §3); `probation_until` doubles
        // as the next check time.
        tx.execute(
            "UPDATE members SET probation_until = ?3 WHERE community_id = ?1 AND member_id = ?2",
            params![
                c.as_bytes(),
                m.as_bytes(),
                int(now.saturating_add(RECHECK_MS))
            ],
        )?;
        return Ok(());
    }
    tx.execute(
        "UPDATE members SET state = 'active', probation_until = NULL \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    let change = json!({ "state": [S::Probation, S::Active] });
    host_audit(tx, c, m, "membership.probation_end", &change, now)?;
    notify(tx, c, m, true, S::Active, now)
}

/// `suspended` → its previous state once `suspended_until` passed.
pub(super) fn end_suspension(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> Result<(), ServiceError> {
    let Some(rec) = members::get(tx, c, m)? else {
        return Ok(());
    };
    if rec.state != S::Suspended || rec.suspended_until.is_none_or(|u| u > now) {
        return Ok(());
    }
    let previous = rec.state_before_suspension.unwrap_or(S::Active);
    tx.execute(
        "UPDATE members SET state = state_before_suspension, state_before_suspension = NULL, \
         suspended_until = NULL WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    let change = json!({ "state": [S::Suspended, previous] });
    host_audit(tx, c, m, "membership.restore", &change, now)?;
    notify(tx, c, m, true, previous, now)
}

/// An expired pending request: the member row is deleted (it authored nothing, `schema.md`)
/// with its binding. A re-admitted key whose old row is still referenced goes back to `left`
/// instead. `true` when a pending member was removed.
pub(super) fn expire(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> Result<bool, ServiceError> {
    let pending = members::get(tx, c, m)?.is_some_and(|r| r.state == S::Pending);
    if pending {
        notify(tx, c, m, false, S::Left, now)?;
    }
    let keys = params![c.as_bytes(), m.as_bytes()];
    tx.execute(
        "DELETE FROM membership_requests WHERE community_id = ?1 AND member_id = ?2",
        keys,
    )?;
    if !pending {
        return Ok(false);
    }
    if tx
        .execute(
            "DELETE FROM members WHERE community_id = ?1 AND member_id = ?2",
            keys,
        )
        .is_err()
    {
        tx.execute(
            "UPDATE members SET state = 'left', exit_reason = 'left', left_at = ?3 \
             WHERE community_id = ?1 AND member_id = ?2",
            params![c.as_bytes(), m.as_bytes(), int(now)],
        )?;
        connections::end_member(tx, c, m, now.saturating_add(END_GRACE_MS))?;
    }
    Ok(true)
}
