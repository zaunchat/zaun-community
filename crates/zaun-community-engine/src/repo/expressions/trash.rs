//! `expression_trash`: images no expression of their community uses any more (§8.16),
//! written by a trigger when the last one goes. The engine's sweep deletes each file and then
//! its row; a row whose image is in use again (created anew meanwhile) is just dropped.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::CommunityId;

use crate::repo::sql::id;

/// Up to `limit` trashed images, oldest first.
///
/// # Errors
/// SQLite errors.
pub fn take(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<(CommunityId, [u8; 32])>> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "SELECT community_id, sha3_256 FROM expression_trash ORDER BY rowid LIMIT ?1",
    )?
    .query_map([limit], |r| {
        let hash: Vec<u8> = r.get(1)?;
        Ok((id(r, 0)?, hash.try_into().unwrap_or([0; 32])))
    })?
    .collect()
}

/// Whether some expression, member avatar or banner, or community picture of `c` uses the
/// image.
///
/// # Errors
/// SQLite errors.
pub fn in_use(conn: &Connection, c: CommunityId, sha3: &[u8; 32]) -> rusqlite::Result<bool> {
    Ok(super::table::image(conn, c, sha3)?.is_some())
}

/// Drops a trash row.
///
/// # Errors
/// SQLite errors.
pub fn forget(conn: &Connection, c: CommunityId, sha3: &[u8; 32]) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM expression_trash WHERE community_id = ?1 AND sha3_256 = ?2",
        params![c.as_bytes(), sha3.as_slice()],
    )?;
    Ok(())
}

/// Every community id on this host, for the orphan sweep.
///
/// # Errors
/// SQLite errors.
pub fn communities(conn: &Connection) -> rusqlite::Result<Vec<CommunityId>> {
    conn.prepare_cached("SELECT community_id FROM communities")?
        .query_map([], |r| id(r, 0))?
        .collect()
}
