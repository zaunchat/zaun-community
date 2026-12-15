//! Member rows for the member commands (specification §8.3; `schema.md` "A ban is one
//! transaction"): paging, nickname and timeout writes, and the removal shared by kick and ban.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RoleId};

use crate::repo::columns::{id, int, opt_int};

/// Sets the display name.
///
/// # Errors
/// SQLite errors.
pub fn set_nickname(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    name: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE members SET nickname = ?3 WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), name],
    )?;
    Ok(())
}

/// Sets or clears (`None`) the timeout end.
///
/// # Errors
/// SQLite errors.
pub fn set_timeout(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    until: Option<u64>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE members SET timeout_until = ?3 WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), opt_int(until)?],
    )?;
    Ok(())
}

/// Ends member `m`'s membership: `banned`, or `left` with `exit_reason 'kicked'`. Deletes its
/// role assignments, member-target overrides, request, slowmode, floors, delivery state and
/// idempotency records (`schema.md`); a kicked member is also forgotten
/// ([`crate::repo::members::state::forget`]). Returns the channels whose overrides changed.
///
/// # Errors
/// SQLite errors.
pub fn remove(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    banned: bool,
    now: u64,
) -> rusqlite::Result<Vec<ChannelId>> {
    let (state, reason) = if banned {
        ("banned", None)
    } else {
        ("left", Some("kicked"))
    };
    conn.execute(
        "UPDATE members SET state = ?3, exit_reason = ?4, left_at = ?5, \
         state_before_suspension = NULL, probation_until = NULL, suspended_until = NULL \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), state, reason, int(now)?],
    )?;
    let mut stmt = conn.prepare(
        "SELECT channel_id FROM permission_overwrites WHERE community_id = ?1 \
         AND target_kind = 'member' AND target_id = ?2 ORDER BY channel_id",
    )?;
    let channels = stmt
        .query_map(params![c.as_bytes(), m.as_bytes()], |row| {
            id(row, 0, ChannelId::from_slice)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    conn.execute(
        "DELETE FROM permission_overwrites WHERE community_id = ?1 AND target_kind = 'member' \
         AND target_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    for table in [
        "member_roles",
        "membership_requests",
        "slowmode_state",
        "member_channel_floor",
        "delivery_state",
        "idempotency",
    ] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE community_id = ?1 AND member_id = ?2"),
            params![c.as_bytes(), m.as_bytes()],
        )?;
    }
    // A banned member keeps its name for the ban list, but not its avatar, bio or banner (§8.3).
    crate::repo::members::avatar::forget(conn, c, m)?;
    crate::repo::members::profile::forget(conn, c, m)?;
    if !banned {
        crate::repo::members::state::forget(conn, c, m)?;
    }
    Ok(channels)
}

/// The members of `c` holding `role`, by id.
///
/// # Errors
/// SQLite errors.
pub fn holders(conn: &Connection, c: CommunityId, role: RoleId) -> rusqlite::Result<Vec<MemberId>> {
    let mut stmt = conn.prepare(
        "SELECT member_id FROM member_roles WHERE community_id = ?1 AND role_id = ?2 \
         ORDER BY member_id",
    )?;
    stmt.query_map(params![c.as_bytes(), role.as_bytes()], |row| {
        id(row, 0, MemberId::from_slice)
    })?
    .collect()
}
