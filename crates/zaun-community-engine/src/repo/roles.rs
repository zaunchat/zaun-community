//! The `roles` table. `@everyone` ([`RoleId::EVERYONE`]) is stored, at position 0.

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{BotId, CommunityId, RoleId};

use crate::repo::sql;

/// A `roles` row, without its community (passed separately; see [`crate::repo`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRecord {
    /// The role; [`RoleId::EVERYONE`] exactly when `position` is 0.
    pub role_id: RoleId,
    /// Display name.
    pub name: String,
    /// Granted permissions, stored bit-cast as `i64`; unknown bits are kept.
    pub permissions: Permissions,
    /// Hierarchy position, unique per community.
    pub position: i64,
    /// RGB colour, `0..=0xFF_FFFF`.
    pub color: Option<u32>,
    /// Shown separately in the member list.
    pub hoist: bool,
    /// May be mentioned by anyone.
    pub mentionable: bool,
    /// Creation time, ms since the Unix epoch.
    pub created_at: u64,
    /// The bot whose managed role this is (permissions.md §2.1).
    pub managed_by: Option<BotId>,
}

const COLUMNS: &str =
    "role_id, name, permissions, position, color, hoist, mentionable, created_at, managed_by";

/// Inserts `rec` into `community`.
///
/// # Errors
/// SQLite errors: an unknown community, a duplicate id or position, or a failed `CHECK`.
pub fn insert(conn: &Connection, community: CommunityId, rec: &RoleRecord) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO roles (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
    ))?
    .execute(params![
        community.as_bytes(),
        rec.role_id.as_bytes(),
        rec.name,
        rec.permissions.to_i64(),
        rec.position,
        rec.color,
        rec.hoist,
        rec.mentionable,
        sql::int(rec.created_at)?,
        rec.managed_by.as_ref().map(BotId::as_bytes),
    ])?;
    Ok(())
}

/// Role `role` of `community`.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(
    conn: &Connection,
    community: CommunityId,
    role: RoleId,
) -> rusqlite::Result<Option<RoleRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM roles WHERE community_id = ?1 AND role_id = ?2"
    ))?
    .query_row(params![community.as_bytes(), role.as_bytes()], decode)
    .optional()
}

/// Every role of `community`, lowest position (`@everyone`) first.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn list(conn: &Connection, community: CommunityId) -> rusqlite::Result<Vec<RoleRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM roles WHERE community_id = ?1 ORDER BY position"
    ))?;
    stmt.query_map([community.as_bytes()], decode)?.collect()
}

fn decode(row: &Row<'_>) -> rusqlite::Result<RoleRecord> {
    Ok(RoleRecord {
        role_id: sql::id(row, 0)?,
        name: row.get(1)?,
        permissions: Permissions::from_i64(row.get(2)?),
        position: row.get(3)?,
        color: row.get(4)?,
        hoist: row.get(5)?,
        mentionable: row.get(6)?,
        created_at: sql::uint(row, 7)?,
        managed_by: sql::opt_id(row, 8)?,
    })
}
