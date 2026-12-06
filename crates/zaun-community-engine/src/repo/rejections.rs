//! The cooldown after `membership.reject` (specification §8.9, S9; `members.rejected_until`,
//! migration 0021). It lives on the rejected member's `left` row, which is never deleted, so
//! nothing grows: one column per member key that ever applied.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::sql;

/// Sets the end of member `m`'s rejection cooldown, ms.
///
/// # Errors
/// SQLite errors.
pub fn set(conn: &Connection, c: CommunityId, m: MemberId, until: u64) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE members SET rejected_until = ?3 WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), sql::int(until)?])?;
    Ok(())
}

/// Whether member key `hash` was rejected from `c` and its cooldown has not ended at `now`.
///
/// # Errors
/// SQLite errors.
pub fn cooling_down(
    conn: &Connection,
    c: CommunityId,
    hash: &[u8; 32],
    now: u64,
) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM members WHERE community_id = ?1 \
         AND member_key_hash = ?2 AND rejected_until > ?3)",
    )?
    .query_row(params![c.as_bytes(), hash, sql::int(now)?], |row| {
        row.get(0)
    })
}
