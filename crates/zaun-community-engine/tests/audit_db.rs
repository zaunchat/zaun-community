//! Direct database edits shared by the reaction, audit and invite-use tests (`#[path]`
//! module; as its own test target it has no tests). Role, member and timeout commands are
//! not used here, so permissions are set in SQL between commands.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{AuditId, ChannelId, CommunityId, MemberId, RoleId};

fn open(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn
}

/// Deletes channel `ch` (its dependent rows cascade), as `channel.delete` would.
pub fn drop_channel(path: &Path, c: CommunityId, ch: ChannelId) {
    open(path)
        .execute(
            "DELETE FROM channels WHERE community_id = ?1 AND channel_id = ?2",
            params![c.as_bytes(), ch.as_bytes()],
        )
        .unwrap();
}

/// Replaces `@everyone`'s permissions.
pub fn set_everyone(path: &Path, c: CommunityId, p: Permissions) {
    open(path)
        .execute(
            "UPDATE roles SET permissions = ?3 WHERE community_id = ?1 AND role_id = ?2",
            params![c.as_bytes(), RoleId::EVERYONE.as_bytes(), p.to_i64()],
        )
        .unwrap();
}

/// Gives member `m` a new role with `p` at `position` (≥ 1, unused).
pub fn grant(path: &Path, c: CommunityId, m: MemberId, p: Permissions, position: i64) -> RoleId {
    let role = RoleId::random().unwrap();
    let conn = open(path);
    conn.execute(
        "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
         VALUES (?1, ?2, 'test role', ?3, ?4, 0)",
        params![c.as_bytes(), role.as_bytes(), p.to_i64(), position],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
        params![c.as_bytes(), m.as_bytes(), role.as_bytes()],
    )
    .unwrap();
    role
}

/// Sets member `m`'s history floor in `ch`: it reads only messages from `floor_seq` on.
pub fn set_floor(path: &Path, c: CommunityId, m: MemberId, ch: ChannelId, floor_seq: u64) {
    let head = floor_seq.saturating_sub(1);
    zaun_community_engine::repo::delivery::set_floor(&open(path), c, m, ch, floor_seq, head, 0)
        .unwrap();
}

/// Times member `m` out until `until`.
pub fn time_out(path: &Path, c: CommunityId, m: MemberId, until: u64) {
    open(path)
        .execute(
            "UPDATE members SET timeout_until = ?3 WHERE community_id = ?1 AND member_id = ?2",
            params![c.as_bytes(), m.as_bytes(), i64::try_from(until).unwrap()],
        )
        .unwrap();
}

/// Inserts an audit row as a careless handler might, with raw `changes` JSON.
pub fn raw_audit(path: &Path, c: CommunityId, actor: MemberId, changes: &str, at: u64) -> AuditId {
    let id = AuditId::random().unwrap();
    open(path)
        .execute(
            "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
             target_kind, target_id, channel_id, reason, changes, created_at) \
             VALUES (?1, ?2, ?3, 'community.update', 'community', NULL, NULL, NULL, ?4, ?5)",
            params![
                id.as_bytes(),
                c.as_bytes(),
                actor.as_bytes(),
                changes,
                i64::try_from(at).unwrap()
            ],
        )
        .unwrap();
    id
}
