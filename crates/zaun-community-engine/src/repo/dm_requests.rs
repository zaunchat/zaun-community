//! `dm_requests`, `dm_blocks` and `member_settings.dm_requests` (migration 0036,
//! specification §8.15.1).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::dm::DmRequestsFrom;
use zaun_community_protocol::ids::{CommunityId, DmRequestId, MemberId};

use crate::repo::sql;

/// A stored request: pending, or declined and kept until it expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRow {
    /// The request.
    pub request_id: DmRequestId,
    /// The requester.
    pub from: MemberId,
    /// The recipient.
    pub to: MemberId,
    /// The requester's note.
    pub note: Option<String>,
    /// The request's X-Wing public key.
    pub kem_pk: Vec<u8>,
    /// The requester's signature.
    pub sig: Vec<u8>,
    /// When it was made, ms.
    pub created_at: u64,
    /// When it expires, ms.
    pub expires_at: u64,
    /// Whether the recipient declined it.
    pub declined: bool,
}

const COLUMNS: &str =
    "request_id, from_member, to_member, note, kem_pk, sig, created_at, expires_at, state";

fn decode(r: &Row<'_>) -> rusqlite::Result<RequestRow> {
    Ok(RequestRow {
        request_id: sql::id(r, 0)?,
        from: sql::id(r, 1)?,
        to: sql::id(r, 2)?,
        note: r.get(3)?,
        kem_pk: r.get(4)?,
        sig: r.get(5)?,
        created_at: sql::uint(r, 6)?,
        expires_at: sql::uint(r, 7)?,
        declined: r.get::<_, String>(8)? == "declined",
    })
}

/// Inserts a new pending request.
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, row: &RequestRow) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO dm_requests (community_id, {COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending')"
    ))?
    .execute(params![
        c.as_bytes(),
        row.request_id.as_bytes(),
        row.from.as_bytes(),
        row.to.as_bytes(),
        row.note,
        row.kem_pk,
        row.sig,
        sql::int(row.created_at)?,
        sql::int(row.expires_at)?,
    ])?;
    Ok(())
}

/// The request `id`, pending or declined.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    id: DmRequestId,
) -> rusqlite::Result<Option<RequestRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_requests WHERE community_id = ?1 AND request_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), id.as_bytes()], decode)
    .optional()
}

/// The request between `from` and `to` (that direction), if any.
///
/// # Errors
/// SQLite errors.
pub fn between(
    conn: &Connection,
    c: CommunityId,
    from: MemberId,
    to: MemberId,
) -> rusqlite::Result<Option<RequestRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_requests WHERE community_id = ?1 AND from_member = ?2 \
         AND to_member = ?3"
    ))?
    .query_row(
        params![c.as_bytes(), from.as_bytes(), to.as_bytes()],
        decode,
    )
    .optional()
}

/// The requests `m` made (`outgoing`) or was sent and has not declined (`!outgoing`), newest
/// first, unexpired at `now`.
///
/// # Errors
/// SQLite errors.
pub fn of(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    outgoing: bool,
    now: u64,
) -> rusqlite::Result<Vec<RequestRow>> {
    let filter = if outgoing {
        "from_member = ?2"
    } else {
        "to_member = ?2 AND state = 'pending'"
    };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_requests WHERE community_id = ?1 AND {filter} \
         AND expires_at > ?3 ORDER BY created_at DESC, request_id"
    ))?;
    let rows = stmt.query_map(params![c.as_bytes(), m.as_bytes(), sql::int(now)?], decode)?;
    rows.collect()
}

/// Requests `m` made since `since`, ms, still stored.
///
/// # Errors
/// SQLite errors.
pub fn sent_since(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    since: u64,
) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "SELECT count(*) FROM dm_requests WHERE community_id = ?1 AND from_member = ?2 \
         AND created_at >= ?3",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes(), sql::int(since)?], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}

/// Marks a request declined.
///
/// # Errors
/// SQLite errors.
pub fn decline(conn: &Connection, c: CommunityId, id: DmRequestId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE dm_requests SET state = 'declined' WHERE community_id = ?1 AND request_id = ?2",
    )?
    .execute(params![c.as_bytes(), id.as_bytes()])?;
    Ok(())
}

/// Deletes a request.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, id: DmRequestId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM dm_requests WHERE community_id = ?1 AND request_id = ?2")?
        .execute(params![c.as_bytes(), id.as_bytes()])?;
    Ok(())
}

/// Every request `m` made or was sent, pending or declined.
///
/// # Errors
/// SQLite errors.
pub fn involving(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Vec<RequestRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_requests WHERE community_id = ?1 \
         AND (from_member = ?2 OR to_member = ?2)"
    ))?;
    let rows = stmt.query_map(params![c.as_bytes(), m.as_bytes()], decode)?;
    rows.collect()
}

/// Up to `limit` requests that expired by `now`, with their community.
///
/// # Errors
/// SQLite errors.
pub fn due(
    conn: &Connection,
    now: u64,
    limit: u32,
) -> rusqlite::Result<Vec<(CommunityId, RequestRow)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM dm_requests WHERE expires_at <= ?1 LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![sql::int(now)?, limit], |r| {
        let c: CommunityId = sql::id(r, 0)?;
        let row = RequestRow {
            request_id: sql::id(r, 1)?,
            from: sql::id(r, 2)?,
            to: sql::id(r, 3)?,
            note: r.get(4)?,
            kem_pk: r.get(5)?,
            sig: r.get(6)?,
            created_at: sql::uint(r, 7)?,
            expires_at: sql::uint(r, 8)?,
            declined: r.get::<_, String>(9)? == "declined",
        };
        Ok((c, row))
    })?;
    rows.collect()
}

/// Who may send `m` requests (default everyone).
///
/// # Errors
/// SQLite errors.
pub fn setting(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<DmRequestsFrom> {
    conn.prepare_cached(
        "SELECT dm_requests FROM member_settings WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        r.get::<_, String>(0)
    })
    .optional()
    .map(|v| match v.as_deref() {
        Some("nobody") => DmRequestsFrom::Nobody,
        _ => DmRequestsFrom::Everyone,
    })
}

/// Sets who may send `m` requests.
///
/// # Errors
/// SQLite errors.
pub fn set_setting(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    from: DmRequestsFrom,
) -> rusqlite::Result<()> {
    let v = match from {
        DmRequestsFrom::Everyone => "everyone",
        DmRequestsFrom::Nobody => "nobody",
    };
    conn.prepare_cached(
        "INSERT INTO member_settings (community_id, member_id, dm_requests) VALUES (?1, ?2, ?3) \
         ON CONFLICT (community_id, member_id) DO UPDATE SET dm_requests = excluded.dm_requests",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), v])?;
    Ok(())
}

/// Whether `m` blocked `blocked`'s requests.
///
/// # Errors
/// SQLite errors.
pub fn blocked(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    blocked: MemberId,
) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT 1 FROM dm_blocks WHERE community_id = ?1 AND member_id = ?2 AND blocked = ?3",
    )?
    .query_row(
        params![c.as_bytes(), m.as_bytes(), blocked.as_bytes()],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

/// Blocks `blocked`'s requests to `m` (idempotent).
///
/// # Errors
/// SQLite errors.
pub fn block(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    blocked: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR IGNORE INTO dm_blocks (community_id, member_id, blocked, created_at) \
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        blocked.as_bytes(),
        sql::int(now)?
    ])?;
    Ok(())
}

/// Takes `blocked` off `m`'s block list.
///
/// # Errors
/// SQLite errors.
pub fn unblock(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    blocked: MemberId,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM dm_blocks WHERE community_id = ?1 AND member_id = ?2 AND blocked = ?3",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), blocked.as_bytes()])?;
    Ok(())
}

/// `m`'s block list, oldest first.
///
/// # Errors
/// SQLite errors.
pub fn blocks(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Vec<MemberId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT blocked FROM dm_blocks WHERE community_id = ?1 AND member_id = ?2 \
         ORDER BY created_at, blocked",
    )?;
    let rows = stmt.query_map(params![c.as_bytes(), m.as_bytes()], |r| sql::id(r, 0))?;
    rows.collect()
}

/// The length of `m`'s block list.
///
/// # Errors
/// SQLite errors.
pub fn block_count(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "SELECT count(*) FROM dm_blocks WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| r.get::<_, i64>(0))
    .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}
