//! Role rows for the role commands (specification §8.4, permissions §2.1, §4.2). Positions
//! stay unique: moves go through negative temporary positions (`schema.md`, "Reorders").

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, RoleId};

use crate::service::member::mr_sql::id;

/// Moves every role at or above `from` up by one, freeing `from`.
///
/// # Errors
/// SQLite errors.
pub fn shift_up(conn: &Connection, c: CommunityId, from: u32) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE roles SET position = -position WHERE community_id = ?1 AND position >= ?2",
        params![c.as_bytes(), from.max(1)],
    )?;
    conn.execute(
        "UPDATE roles SET position = 1 - position WHERE community_id = ?1 AND position < 0",
        [c.as_bytes()],
    )?;
    Ok(())
}

/// Moves every role above `gap` down by one, closing the hole a deleted role left.
///
/// # Errors
/// SQLite errors.
pub fn close_gap(conn: &Connection, c: CommunityId, gap: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE roles SET position = -position WHERE community_id = ?1 AND position > ?2",
        params![c.as_bytes(), gap.max(0)],
    )?;
    conn.execute(
        "UPDATE roles SET position = -position - 1 WHERE community_id = ?1 AND position < 0",
        [c.as_bytes()],
    )?;
    Ok(())
}

/// Sets the positions of the listed roles; the final positions must be unique among all roles.
///
/// # Errors
/// SQLite errors, including a position clash (`UNIQUE`).
pub fn set_positions(
    conn: &Connection,
    c: CommunityId,
    moves: &[(RoleId, u32)],
) -> rusqlite::Result<()> {
    for sign in [-1i64, 1] {
        for (role, to) in moves {
            conn.execute(
                "UPDATE roles SET position = ?3 WHERE community_id = ?1 AND role_id = ?2",
                params![c.as_bytes(), role.as_bytes(), sign * i64::from(*to)],
            )?;
        }
    }
    Ok(())
}

/// Writes a role's mutable fields (not its position).
///
/// # Errors
/// SQLite errors.
pub fn update(
    conn: &Connection,
    c: CommunityId,
    r: &crate::repo::roles::RoleRecord,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE roles SET name = ?3, permissions = ?4, color = ?5, hoist = ?6, mentionable = ?7 \
         WHERE community_id = ?1 AND role_id = ?2",
        params![
            c.as_bytes(),
            r.role_id.as_bytes(),
            r.name,
            r.permissions.to_i64(),
            r.color,
            r.hoist,
            r.mentionable
        ],
    )?;
    Ok(())
}

/// Deletes `role` with its assignments, invitation defaults and overrides (permissions §4.2).
/// Returns the channels whose overrides changed.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, role: RoleId) -> rusqlite::Result<Vec<ChannelId>> {
    let mut stmt = conn.prepare(
        "SELECT channel_id FROM permission_overwrites WHERE community_id = ?1 \
         AND target_kind = 'role' AND target_id = ?2 ORDER BY channel_id",
    )?;
    let channels = stmt
        .query_map(params![c.as_bytes(), role.as_bytes()], |row| {
            id(row, 0, ChannelId::from_slice)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    conn.execute(
        "DELETE FROM permission_overwrites WHERE community_id = ?1 AND target_kind = 'role' \
         AND target_id = ?2",
        params![c.as_bytes(), role.as_bytes()],
    )?;
    for table in ["member_roles", "invite_roles", "roles"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE community_id = ?1 AND role_id = ?2"),
            params![c.as_bytes(), role.as_bytes()],
        )?;
    }
    Ok(channels)
}
