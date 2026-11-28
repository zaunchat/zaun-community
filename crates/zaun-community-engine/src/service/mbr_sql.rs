//! Membership state transitions and the approval queue (`schema.md` "Transaction
//! boundaries": approval, rejection, suspension). Every statement filters by community.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState as S;

/// A `u64` as an SQLite integer.
pub(super) fn int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// A 16-byte id column.
pub(super) fn id16(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<[u8; 16]> {
    let bytes: Vec<u8> = row.get(idx)?;
    bytes.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(idx, rusqlite::types::Type::Blob, "id".into())
    })
}

const fn state_text(s: S) -> &'static str {
    match s {
        S::Pending => "pending",
        S::Probation => "probation",
        S::Active => "active",
        S::Suspended => "suspended",
        S::Banned => "banned",
        S::Left => "left",
    }
}

/// `pending` → `probation`/`active` (approval): admission fields set, request row deleted.
pub(super) fn admit(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    state: S,
    probation_until: Option<u64>,
    by: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE members SET state = ?3, joined_at = ?4, approved_at = ?4, approved_by = ?5, \
         probation_until = ?6 WHERE community_id = ?1 AND member_id = ?2",
        params![
            c.as_bytes(),
            m.as_bytes(),
            state_text(state),
            int(now)?,
            by.as_bytes(),
            probation_until.map(int).transpose()?,
        ],
    )?;
    delete_request(tx, c, m)
}

/// `probation` → `active`.
pub(super) fn promote(tx: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE members SET state = 'active', probation_until = NULL \
         WHERE community_id = ?1 AND member_id = ?2 AND state = 'probation'",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    Ok(())
}

/// `pending` → `left` with `exit_reason 'rejected'`; the request row goes.
pub(super) fn reject(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE members SET state = 'left', exit_reason = 'rejected', left_at = ?3 \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), int(now)?],
    )?;
    delete_request(tx, c, m)
}

/// `probation`/`active` → `suspended` (roles and floors kept).
pub(super) fn suspend(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    previous: S,
    until: Option<u64>,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE members SET state = 'suspended', state_before_suspension = ?3, \
         suspended_until = ?4 WHERE community_id = ?1 AND member_id = ?2",
        params![
            c.as_bytes(),
            m.as_bytes(),
            state_text(previous),
            until.map(int).transpose()?
        ],
    )?;
    Ok(())
}

/// `suspended` → its previous state.
pub(super) fn restore(tx: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE members SET state = state_before_suspension, state_before_suspension = NULL, \
         suspended_until = NULL WHERE community_id = ?1 AND member_id = ?2 AND state = 'suspended'",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    Ok(())
}

fn delete_request(tx: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM membership_requests WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    Ok(())
}
