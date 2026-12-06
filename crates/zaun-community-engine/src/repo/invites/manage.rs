//! Invitation listing, use counting and revocation (specification §8.6).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, InviteId, MemberId, RoleId};

use crate::repo::invites::{COLUMNS, InviteRecord, decode};
use crate::repo::sql;

/// Unrevoked invitations of `c` (only `creator`'s when given), by id after `after`.
///
/// # Errors
/// SQLite errors.
pub fn list(
    conn: &Connection,
    c: CommunityId,
    creator: Option<MemberId>,
    after: Option<InviteId>,
    limit: u32,
) -> rusqlite::Result<Vec<InviteRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM invites WHERE community_id = ?1 AND revoked_at IS NULL \
         AND (?2 IS NULL OR created_by = ?2) AND invite_id > ?3 ORDER BY invite_id LIMIT ?4"
    ))?;
    let after = after.map_or([0u8; 16], |a| *a.as_bytes());
    let creator = creator.map(|m| *m.as_bytes());
    stmt.query_map(params![c.as_bytes(), creator, after, limit], decode)?
        .collect()
}

/// Counts one use (the `CHECK` on `uses` is the last line of defence against over-use).
///
/// # Errors
/// SQLite errors.
pub fn add_use(conn: &Connection, c: CommunityId, id: InviteId) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE invites SET uses = uses + 1 WHERE community_id = ?1 AND invite_id = ?2",
        params![c.as_bytes(), id.as_bytes()],
    )?;
    Ok(())
}

/// Revokes an invitation manually.
///
/// # Errors
/// SQLite errors.
pub fn revoke(conn: &Connection, c: CommunityId, id: InviteId, now: u64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE invites SET revoked_at = ?3, revoked_reason = 'manual' \
         WHERE community_id = ?1 AND invite_id = ?2 AND revoked_at IS NULL",
        params![c.as_bytes(), id.as_bytes(), sql::int(now)?],
    )?;
    Ok(())
}

/// The default roles of an invitation.
///
/// # Errors
/// SQLite errors.
pub fn roles(conn: &Connection, c: CommunityId, id: InviteId) -> rusqlite::Result<Vec<RoleId>> {
    let mut stmt = conn
        .prepare("SELECT role_id FROM invite_roles WHERE community_id = ?1 AND invite_id = ?2")?;
    stmt.query_map(params![c.as_bytes(), id.as_bytes()], |row| sql::id(row, 0))?
        .collect()
}
