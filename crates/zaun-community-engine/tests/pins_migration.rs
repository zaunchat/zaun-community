//! Migration 0027 gives `PIN_MESSAGES` to whoever held `MANAGE_MESSAGES` (permissions §1.1):
//! roles (a bot's managed role aside), override allows and denies, and newcomer masks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::os::unix::fs::PermissionsExt;

use rusqlite::{Connection, params};
use zaun_community_engine::db::{MIGRATIONS, Writer};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MemberId};

const MM: P = P::MANAGE_MESSAGES;
const PIN: P = P::PIN_MESSAGES;

fn at_version_26(path: &std::path::Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let tx = conn.transaction().unwrap();
    for m in MIGRATIONS.iter().filter(|m| m.version <= 26) {
        tx.execute_batch(m.sql).unwrap();
    }
    tx.pragma_update(None, "user_version", 26).unwrap();
    tx.commit().unwrap();
    conn
}

fn perms(conn: &Connection, sql: &str, id: &[u8]) -> P {
    P::from_i64(conn.query_row(sql, [id], |r| r.get(0)).unwrap())
}

#[test]
fn manage_messages_holders_get_pin_messages_and_nobody_else_does() {
    let (_dir, path) = common::temp_db();
    let c = common::community_id(1);
    let (owner, newcomer) = (MemberId::random().unwrap(), MemberId::random().unwrap());
    let ch = ChannelId::random().unwrap();
    let role = |n: u8| [n; 16];
    {
        let conn = at_version_26(&path);
        let cb = c.as_bytes();
        conn.execute(
            "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
             delegation, delegation_sig, delegation_epoch, state, created_at) \
             VALUES (?1, x'01', x'01', 1, x'01', x'01', 1, 'active', 0)",
            params![cb],
        )
        .unwrap();
        for (m, newcomer_mask) in [(owner, None), (newcomer, Some(MM | P::SEND_MESSAGES))] {
            conn.execute(
                "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
                 nickname, state, requested_at, joined_at, admission_newcomer) \
                 VALUES (?1, ?2, ?3, ?3, 'a', 'active', 1, 1, ?4)",
                params![
                    cb,
                    m.as_bytes(),
                    m.as_bytes().repeat(2),
                    newcomer_mask.map(P::to_i64)
                ],
            )
            .unwrap();
        }
        let roles = [
            (role(1), MM | P::VIEW_CHANNEL, None),
            (role(2), P::SEND_MESSAGES, None),
            // A bot's managed role: its bits are the bot's grant.
            (role(3), MM, Some([9u8; 16])),
        ];
        for (i, (id, p, managed)) in roles.into_iter().enumerate() {
            conn.execute(
                "INSERT INTO roles (community_id, role_id, name, permissions, position, \
                 created_at, managed_by) VALUES (?1, ?2, 'r', ?3, ?4, 1, ?5)",
                params![cb, id, p.to_i64(), i64::try_from(i).unwrap() + 1, managed],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO channels (community_id, channel_id, kind, name, position, created_at) \
             VALUES (?1, ?2, 'text', 'general', 0, 1)",
            params![cb, ch.as_bytes()],
        )
        .unwrap();
        let overrides = [
            (role(1), P::empty(), MM),
            (role(2), MM | P::SEND_MESSAGES, P::empty()),
            (zero(), P::ADD_REACTIONS, P::SEND_MESSAGES),
        ];
        for (target, allow, deny) in overrides {
            conn.execute(
                "INSERT INTO permission_overwrites (community_id, channel_id, target_kind, \
                 target_id, allow, deny) VALUES (?1, ?2, 'role', ?3, ?4, ?5)",
                params![cb, ch.as_bytes(), target, allow.to_i64(), deny.to_i64()],
            )
            .unwrap();
        }
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let w = Writer::open(&path).unwrap();
    assert_eq!(
        w.schema_version().unwrap(),
        i64::from(zaun_community_engine::db::SCHEMA_VERSION)
    );
    let conn = w.conn();
    let role_bits = |id: [u8; 16]| {
        perms(
            conn,
            "SELECT permissions FROM roles WHERE role_id = ?1",
            &id,
        )
    };
    assert_eq!(role_bits(role(1)), MM | PIN | P::VIEW_CHANNEL);
    assert_eq!(role_bits(role(2)), P::SEND_MESSAGES);
    assert_eq!(
        role_bits(role(3)),
        MM,
        "a managed role keeps its bot's grant"
    );
    let allow_deny = |id: [u8; 16]| {
        conn.query_row(
            "SELECT allow, deny FROM permission_overwrites WHERE target_id = ?1",
            [id],
            |r| Ok((P::from_i64(r.get(0)?), P::from_i64(r.get(1)?))),
        )
        .unwrap()
    };
    // A channel that took MANAGE_MESSAGES away takes pinning away too.
    assert_eq!(allow_deny(role(1)), (P::empty(), MM | PIN));
    assert_eq!(
        allow_deny(role(2)),
        (MM | PIN | P::SEND_MESSAGES, P::empty())
    );
    assert_eq!(allow_deny(zero()), (P::ADD_REACTIONS, P::SEND_MESSAGES));
    let mask = |m: MemberId| {
        conn.query_row(
            "SELECT admission_newcomer FROM members WHERE member_id = ?1",
            [m.as_bytes()],
            |r| r.get::<_, Option<i64>>(0),
        )
        .unwrap()
        .map(P::from_i64)
    };
    assert_eq!(mask(newcomer), Some(MM | PIN | P::SEND_MESSAGES));
    assert_eq!(mask(owner), None);
}

const fn zero() -> [u8; 16] {
    [0; 16]
}
