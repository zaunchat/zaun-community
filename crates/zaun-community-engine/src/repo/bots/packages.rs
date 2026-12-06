//! `bot_packages`: package bytes by SHA3-256 of the whole file, per community.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::CommunityId;

use crate::repo::sql;

/// Stores `bytes` under `sha3` (kept if already there).
///
/// # Errors
/// SQLite errors.
pub fn put_package(
    conn: &Connection,
    c: CommunityId,
    sha3: [u8; 32],
    bytes: &[u8],
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR IGNORE INTO bot_packages (community_id, sha3, bytes, created_at) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![c.as_bytes(), sha3.to_vec(), bytes, sql::int(now)?])?;
    Ok(())
}

/// The bytes stored under `sha3`.
///
/// # Errors
/// SQLite errors.
pub fn package(
    conn: &Connection,
    c: CommunityId,
    sha3: [u8; 32],
) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.prepare_cached("SELECT bytes FROM bot_packages WHERE community_id = ?1 AND sha3 = ?2")?
        .query_row(params![c.as_bytes(), sha3.to_vec()], |r| r.get(0))
        .optional()
}

/// Deletes the package unless a bot of the community still names it.
///
/// # Errors
/// SQLite errors.
pub fn delete_package_if_unused(
    conn: &Connection,
    c: CommunityId,
    sha3: [u8; 32],
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM bot_packages WHERE community_id = ?1 AND sha3 = ?2 AND NOT EXISTS (SELECT 1 \
         FROM bots WHERE community_id = ?1 AND (package_sha3 = ?2 OR previous_sha3 = ?2 OR \
         pending_sha3 = ?2))",
    )?
    .execute(params![c.as_bytes(), sha3.to_vec()])?;
    Ok(())
}
