//! SQL of community administration (specification §8.1): the host-managed settings, the
//! descriptor row, the accepted revisions (the rotation chain is derived from them), the icon
//! and the bindings of a community this host stops operating.
//!
//! Mounted under `service::community_admin` (the shared `repo/mod.rs` is not edited), so the
//! integer conversions of `repo::sql` are repeated here.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::communities::{CommunityRecord, expires_column};

/// A `u64` as SQLite's `i64`.
fn int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Replaces `communities.settings` (a JSON object as text).
///
/// # Errors
/// SQLite errors.
pub(super) fn set_settings(
    conn: &Connection,
    c: CommunityId,
    settings: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE communities SET settings = ?2 WHERE community_id = ?1",
        params![c.as_bytes(), settings],
    )?;
    Ok(())
}

/// Stores an accepted descriptor and delegation, the owner and the state.
///
/// # Errors
/// SQLite errors.
pub(super) fn replace(
    conn: &Connection,
    c: CommunityId,
    rec: &CommunityRecord,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE communities SET descriptor = ?2, descriptor_sig = ?3, revision = ?4, \
         delegation = ?5, delegation_sig = ?6, delegation_epoch = ?7, owner_member_id = ?8, \
         state = ?9, delegation_expires_at = ?10 WHERE community_id = ?1",
        params![
            c.as_bytes(),
            rec.descriptor,
            rec.descriptor_sig,
            int(rec.revision)?,
            rec.delegation,
            rec.delegation_sig,
            int(rec.delegation_epoch)?,
            rec.owner_member_id.as_ref().map(MemberId::as_bytes),
            rec.state.as_str(),
            expires_column(rec.delegation_expires_at),
        ],
    )?;
    Ok(())
}

/// The canonical bytes of every accepted descriptor revision, oldest first.
///
/// # Errors
/// SQLite errors.
pub(super) fn revisions(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare(
        "SELECT descriptor FROM community_descriptor_history WHERE community_id = ?1 \
         ORDER BY revision",
    )?;
    stmt.query_map([c.as_bytes()], |row| row.get(0))?.collect()
}

/// Whether descriptor revision `revision` of `c` is already stored.
///
/// # Errors
/// SQLite errors (a revision over `i64::MAX` cannot be stored, so it is an error too).
pub(super) fn has_revision(
    conn: &Connection,
    c: CommunityId,
    revision: u64,
) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM community_descriptor_history \
         WHERE community_id = ?1 AND revision = ?2)",
        params![c.as_bytes(), int(revision)?],
        |row| row.get(0),
    )
}

/// The stored icon: `(icon_hash, icon)`.
///
/// # Errors
/// SQLite errors.
pub(super) fn icon(
    conn: &Connection,
    c: CommunityId,
) -> rusqlite::Result<Option<(Vec<u8>, Vec<u8>)>> {
    conn.query_row(
        "SELECT icon_hash, icon FROM community_icons WHERE community_id = ?1",
        [c.as_bytes()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Stores the icon, replacing the previous one.
///
/// # Errors
/// SQLite errors (`CHECK` on the size).
pub(super) fn put_icon(
    conn: &Connection,
    c: CommunityId,
    hash: &[u8; 32],
    icon: &[u8],
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO community_icons (community_id, icon_hash, icon) VALUES (?1, ?2, ?3) \
         ON CONFLICT (community_id) DO UPDATE SET icon_hash = excluded.icon_hash, \
         icon = excluded.icon",
        params![c.as_bytes(), hash, icon],
    )?;
    Ok(())
}

/// Deletes the icon.
///
/// # Errors
/// SQLite errors.
pub(super) fn drop_icon(conn: &Connection, c: CommunityId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM community_icons WHERE community_id = ?1",
        [c.as_bytes()],
    )?;
    Ok(())
}

/// Marks every connection bound to `c` as closing at `close_at` (§4.3: the host stops
/// operating the community).
///
/// # Errors
/// SQLite errors.
pub(super) fn end_bindings(
    conn: &Connection,
    c: CommunityId,
    close_at: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE connections SET state = 'closing', deadline_at = ?2 WHERE community_id = ?1",
        params![c.as_bytes(), int(close_at)?],
    )?;
    Ok(())
}
