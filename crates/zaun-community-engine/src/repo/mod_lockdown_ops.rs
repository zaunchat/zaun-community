//! Ending lockdowns, the expiry lookup and lockdown retention (specification §8.10,
//! `schema.md` "Retention and eviction").

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, LockdownId, MemberId};

use crate::service::moderation::mod_codec as sql;

/// Ends lockdown `id` of `c` at `at`; `by` is `None` for the host timer.
///
/// # Errors
/// SQLite errors.
pub(crate) fn end(
    conn: &Connection,
    c: CommunityId,
    id: LockdownId,
    at: u64,
    by: Option<MemberId>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE lockdowns SET ended_at = ?3, ended_by = ?4 \
         WHERE community_id = ?1 AND lockdown_id = ?2 AND ended_at IS NULL",
        params![
            c.as_bytes(),
            id.as_bytes(),
            sql::int(at)?,
            by.as_ref().map(MemberId::as_bytes)
        ],
    )?;
    Ok(())
}

/// Communities whose open lockdown has expired by `now` (host-wide, for the timer).
///
/// # Errors
/// SQLite errors.
pub(crate) fn due(conn: &Connection, now: u64) -> rusqlite::Result<Vec<CommunityId>> {
    let mut stmt = conn.prepare(
        "SELECT community_id FROM lockdowns WHERE ended_at IS NULL AND expires_at <= ?1 \
         ORDER BY community_id",
    )?;
    let rows = stmt.query_map([sql::int(now)?], |row| sql::id(row, 0))?;
    rows.collect()
}

/// Deletes lockdowns that ended before `before` (`schema.md`: after the audit retention).
///
/// # Errors
/// SQLite errors.
pub(crate) fn purge(conn: &Connection, before: u64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM lockdowns WHERE ended_at IS NOT NULL AND ended_at < ?1",
        [sql::int(before)?],
    )
}
