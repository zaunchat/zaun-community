//! `expression_uploads`: the image a member is uploading, one per member (§8.16). Eviction:
//! a new image replaces the old one, `expression.create` takes it, and [`expire`] drops it an
//! hour after its last piece.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

/// How long a staged image waits for its next piece or its `expression.create`, ms.
pub const UPLOAD_WINDOW_MS: u64 = 60 * 60_000;

/// A member's staged image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    /// SHA3-256 the whole image must have.
    pub sha3_256: Vec<u8>,
    /// Its declared size.
    pub size: u64,
    /// The bytes received so far.
    pub data: Vec<u8>,
}

fn sql_int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
}

/// The member's staged image.
///
/// # Errors
/// SQLite errors.
pub fn get(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Option<Staged>> {
    conn.prepare_cached(
        "SELECT sha3_256, size, data FROM expression_uploads WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        Ok(Staged {
            sha3_256: r.get(0)?,
            size: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
            data: r.get(2)?,
        })
    })
    .optional()
}

/// Stores the member's staged image, replacing any other, until `now` + the window.
///
/// # Errors
/// SQLite errors.
pub fn put(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    s: &Staged,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO expression_uploads \
         (community_id, member_id, sha3_256, size, data, deadline_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            c.as_bytes(),
            m.as_bytes(),
            s.sha3_256,
            sql_int(s.size)?,
            s.data,
            sql_int(now.saturating_add(UPLOAD_WINDOW_MS))?
        ],
    )?;
    Ok(())
}

/// Forgets the member's staged image.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM expression_uploads WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    Ok(())
}

/// Drops every staged image past its deadline; returns how many.
///
/// # Errors
/// SQLite errors.
pub fn expire(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM expression_uploads WHERE deadline_at <= ?1",
        [sql_int(now)?],
    )
}
