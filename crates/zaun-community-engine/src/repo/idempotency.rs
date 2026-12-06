//! The `idempotency` table (specification §7.3): bound connections' records.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId, RequestId};

use crate::repo::sql;

/// The most records kept per member (`schema.md`, "Retention and eviction").
pub const PER_MEMBER: i64 = 1_000;

/// A stored record: the command type, the body hash and the response envelope JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The command `type`.
    pub command: String,
    /// SHA3-256 of the body text as received.
    pub body_hash: [u8; 32],
    /// The response envelope JSON.
    pub response: String,
}

/// The record for `(c, m, request)` if one is unexpired at `now`.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    request: RequestId,
    now: u64,
) -> rusqlite::Result<Option<Record>> {
    conn.prepare_cached(
        "SELECT command, body_hash, response FROM idempotency \
         WHERE community_id = ?1 AND member_id = ?2 AND request_id = ?3 AND expires_at > ?4",
    )?
    .query_row(
        params![
            c.as_bytes(),
            m.as_bytes(),
            request.as_bytes(),
            sql::int(now)?
        ],
        |row| {
            let response: Vec<u8> = row.get(2)?;
            Ok(Record {
                command: row.get(0)?,
                body_hash: sql::array(row, 1)?,
                response: String::from_utf8(response).unwrap_or_default(),
            })
        },
    )
    .optional()
}

/// Stores a record (replacing an expired one with the same key), then evicts the member's
/// oldest records beyond [`PER_MEMBER`].
///
/// # Errors
/// SQLite errors.
pub fn put(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    request: RequestId,
    rec: &Record,
    now: u64,
    expires: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO idempotency (community_id, member_id, request_id, command, \
         body_hash, response, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        request.as_bytes(),
        rec.command,
        rec.body_hash,
        rec.response.as_bytes(),
        sql::int(now)?,
        sql::int(expires)?,
    ])?;
    // At most PER_MEMBER records per member (schema.md): the oldest go first.
    conn.prepare_cached(
        "DELETE FROM idempotency WHERE rowid IN (SELECT rowid FROM idempotency \
         WHERE community_id = ?1 AND member_id = ?2 \
         ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?3)",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), PER_MEMBER])?;
    Ok(())
}

/// Deletes up to [`BATCH`](crate::repo::retention::BATCH) expired records; returns how many.
///
/// # Errors
/// SQLite errors.
pub fn purge(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM idempotency WHERE rowid IN (SELECT rowid FROM idempotency \
         WHERE expires_at <= ?1 LIMIT ?2)",
    )?
    .execute(params![
        sql::int(now)?,
        crate::repo::retention::BATCH as i64
    ])
}
