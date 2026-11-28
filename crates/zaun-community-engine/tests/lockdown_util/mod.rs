//! Raw database seeding for the lockdown and report tests: the role and member commands are
//! not implemented yet, so roles, timeouts and policy masks are written directly.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use rusqlite::{Connection, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::RoleId;

use crate::support::{Client, Net};

/// A second connection to the engine's database.
pub fn db(net: &Net) -> Connection {
    Connection::open(&net.path).unwrap()
}

/// Gives `who` a new role with `perms` at `position` (≥ 1, unique per community).
pub fn grant(net: &Net, who: &Client, perms: Permissions, position: u32) {
    let (c, m) = (who.community.unwrap(), who.member.unwrap());
    let role = RoleId::random().unwrap();
    let conn = db(net);
    conn.execute(
        "INSERT INTO roles (community_id, role_id, name, permissions, position, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![
            c.as_bytes(),
            role.as_bytes(),
            format!("r{position}"),
            perms.to_i64(),
            position
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3)",
        params![c.as_bytes(), m.as_bytes(), role.as_bytes()],
    )
    .unwrap();
}

/// Sets `@everyone`'s permissions in `who`'s community.
pub fn set_everyone(net: &Net, who: &Client, perms: Permissions) {
    db(net)
        .execute(
            "UPDATE roles SET permissions = ?2 WHERE community_id = ?1 AND position = 0",
            params![who.community.unwrap().as_bytes(), perms.to_i64()],
        )
        .unwrap();
}

/// Times `who` out until `until` (ms).
pub fn time_out(net: &Net, who: &Client, until: u64) {
    db(net)
        .execute(
            "UPDATE members SET timeout_until = ?3 WHERE community_id = ?1 AND member_id = ?2",
            params![
                who.community.unwrap().as_bytes(),
                who.member.unwrap().as_bytes(),
                i64::try_from(until).unwrap()
            ],
        )
        .unwrap();
}

/// Sets the admission policy's `newcomer_restrictions`.
pub fn set_newcomers(net: &Net, who: &Client, mask: Permissions) {
    db(net)
        .execute(
            "UPDATE admission_policy SET newcomer_restrictions = ?2 WHERE community_id = ?1",
            params![who.community.unwrap().as_bytes(), mask.to_i64()],
        )
        .unwrap();
}

/// Audit actions recorded in `who`'s community, oldest first.
pub fn audit_actions(net: &Net, who: &Client) -> Vec<String> {
    let conn = db(net);
    let mut stmt = conn
        .prepare("SELECT action FROM audit_log WHERE community_id = ?1 ORDER BY seq")
        .unwrap();
    stmt.query_map([who.community.unwrap().as_bytes()], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}
