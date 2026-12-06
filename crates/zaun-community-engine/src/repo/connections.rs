//! The host-wide `connections` table: the binding that authenticates every command
//! (ADR-0005). Reassembly and flow-control state are in memory only (`schema.md`).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::sql;

/// The `connections.transport` value the engine writes; the adapter's own name for the
/// connection is `transport_ref`.
pub const TRANSPORT: &str = "adapter";

/// A `connections` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnRow {
    /// Host-local id.
    pub conn_id: i64,
    /// The adapter's handle.
    pub transport_ref: String,
    /// `unbound`, `bound` or `closing`.
    pub state: String,
    /// The binding, when bound or closing.
    pub binding: Option<(CommunityId, MemberId)>,
    /// Unbound deadline or closing time.
    pub deadline_at: Option<u64>,
    /// A closing connection's `member.removed` reason (JSON), when its member was removed.
    pub removed: Option<String>,
}

/// Inserts an unbound connection; returns its id.
///
/// # Errors
/// SQLite errors, including a duplicate `transport_ref`.
pub fn insert_unbound(
    conn: &Connection,
    tref: &str,
    now: u64,
    deadline: u64,
) -> rusqlite::Result<i64> {
    conn.prepare_cached(
        "INSERT INTO connections (transport, transport_ref, state, created_at, deadline_at, \
         last_seen_at) VALUES (?1, ?2, 'unbound', ?3, ?4, ?3)",
    )?
    .execute(params![
        TRANSPORT,
        tref,
        sql::int(now)?,
        sql::int(deadline)?
    ])?;
    Ok(conn.last_insert_rowid())
}

/// Binds connection `id` to `(c, m)`, first deleting any older connection of that member
/// (one connection per member in v1).
///
/// # Errors
/// SQLite errors.
pub fn bind(
    conn: &Connection,
    id: i64,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM connections WHERE community_id = ?1 AND member_id = ?2 AND conn_id != ?3",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), id])?;
    conn.prepare_cached(
        "UPDATE connections SET state = 'bound', community_id = ?2, member_id = ?3, \
         deadline_at = NULL, last_seen_at = ?4 WHERE conn_id = ?1",
    )?
    .execute(params![id, c.as_bytes(), m.as_bytes(), sql::int(now)?])?;
    Ok(())
}

/// Marks the connections of member `(c, m)` as closing at `close_at` (binding ended, §6.1).
///
/// # Errors
/// SQLite errors.
pub fn end_member(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    close_at: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE connections SET state = 'closing', deadline_at = ?3 \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), sql::int(close_at)?])?;
    Ok(())
}

/// Marks connection `id` seen at `now` (`last_seen_at`): its client said hello.
///
/// # Errors
/// SQLite errors.
pub fn touch(conn: &Connection, id: i64, now: u64) -> rusqlite::Result<()> {
    conn.prepare_cached("UPDATE connections SET last_seen_at = ?2 WHERE conn_id = ?1")?
        .execute(params![id, sql::int(now)?])?;
    Ok(())
}

/// When the connection bound to `(c, m)` was last seen, with its id, if there is one.
///
/// # Errors
/// SQLite errors.
pub fn bound_seen(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<(i64, u64)>> {
    use rusqlite::OptionalExtension;
    conn.prepare_cached(
        "SELECT conn_id, last_seen_at FROM connections WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        Ok((r.get(0)?, u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0)))
    })
    .optional()
}

/// Deletes connection `id`.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM connections WHERE conn_id = ?1")?
        .execute([id])?;
    Ok(())
}

/// Ends `(c, m)`'s binding because the member was removed (`reason`, the `member.removed`
/// reason as JSON): the connection closes at `close_at` unless its client says hello first
/// (specification §6.1).
///
/// # Errors
/// SQLite errors.
pub fn end_removed(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    reason: &str,
    close_at: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE connections SET state = 'closing', deadline_at = ?3, removed = ?4 \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        sql::int(close_at)?,
        reason
    ])?;
    Ok(())
}

/// A closing connection's new deadline (a removed member's hello starts the grace period).
///
/// # Errors
/// SQLite errors.
pub fn close_at(conn: &Connection, id: i64, at: u64) -> rusqlite::Result<()> {
    conn.prepare_cached("UPDATE connections SET deadline_at = ?2 WHERE conn_id = ?1")?
        .execute(params![id, sql::int(at)?])?;
    Ok(())
}

/// Every connection, for restoring in-memory state on open.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn all(conn: &Connection) -> rusqlite::Result<Vec<ConnRow>> {
    let mut stmt = conn.prepare_cached(
        "SELECT conn_id, transport_ref, state, community_id, member_id, deadline_at, removed \
         FROM connections WHERE transport = ?1 ORDER BY conn_id",
    )?;
    stmt.query_map([TRANSPORT], |row| {
        let c: Option<CommunityId> = sql::opt_id(row, 3)?;
        let m: Option<MemberId> = sql::opt_id(row, 4)?;
        Ok(ConnRow {
            conn_id: row.get(0)?,
            transport_ref: row.get(1)?,
            state: row.get(2)?,
            binding: c.zip(m),
            deadline_at: sql::opt_uint(row, 5)?,
            removed: row.get(6)?,
        })
    })?
    .collect()
}
