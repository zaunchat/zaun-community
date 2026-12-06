//! `member_status`: members' custom status text and emoji (specification §8.3).

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::sql;

/// A member's custom status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// The text.
    pub text: Option<String>,
    /// The emoji.
    pub emoji: Option<String>,
    /// When it clears, ms.
    pub expires_at: Option<u64>,
}

/// The status of `(c, m)`, if any.
///
/// # Errors
/// SQLite errors.
pub fn get(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Option<Status>> {
    conn.prepare_cached(
        "SELECT text, emoji, expires_at FROM member_status WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        Ok(Status {
            text: r.get(0)?,
            emoji: r.get(1)?,
            expires_at: sql::opt_uint(r, 2)?,
        })
    })
    .optional()
}

/// Replaces the status of `(c, m)`; a status with neither text nor emoji deletes it.
///
/// # Errors
/// SQLite errors.
pub fn set(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    status: &Status,
    now: u64,
) -> rusqlite::Result<()> {
    if status.text.is_none() && status.emoji.is_none() {
        conn.prepare_cached(
            "DELETE FROM member_status WHERE community_id = ?1 AND member_id = ?2",
        )?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
        return Ok(());
    }
    conn.prepare_cached(
        "INSERT OR REPLACE INTO member_status (community_id, member_id, text, emoji, expires_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        status.text,
        status.emoji,
        sql::opt_int(status.expires_at)?,
        sql::int(now)?,
    ])?;
    Ok(())
}

/// Deletes and returns every status whose `expires_at` is at or before `now`.
///
/// # Errors
/// SQLite errors.
pub fn take_expired(conn: &Connection, now: u64) -> rusqlite::Result<Vec<(CommunityId, MemberId)>> {
    let now = sql::int(now)?;
    let due = conn
        .prepare_cached(
            "SELECT community_id, member_id FROM member_status WHERE expires_at IS NOT NULL \
             AND expires_at <= ?1",
        )?
        .query_map(params![now], |r| Ok((sql::id(r, 0)?, sql::id(r, 1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    conn.prepare_cached(
        "DELETE FROM member_status WHERE expires_at IS NOT NULL AND expires_at <= ?1",
    )?
    .execute(params![now])?;
    Ok(due)
}
