//! Migration 0024 (custom emoji and stickers, specification §8.16): the audit log keeps its
//! rows and takes the `expression` target, an image goes to the trash only when its last
//! expression goes, and a deleted message's stickers go with its content.

use rusqlite::{Connection, params};

use super::*;

fn before_0024() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    // Rows without their community, members and messages: only these tables are under test.
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let before: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .filter(|m| m.version < 24)
        .collect();
    apply(&mut conn, &before).unwrap();
    conn
}

const AUDIT: &str = "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
    target_kind, created_at) VALUES (?1, x'01', x'07070707070707070707070707070707', ?2, ?3, 5)";

#[test]
fn migration_0024_keeps_the_audit_log_and_lets_it_name_an_expression() {
    let mut conn = before_0024();
    conn.execute(AUDIT, params![vec![1u8; 16], "role.update", "role"])
        .unwrap();
    assert!(
        conn.execute(
            AUDIT,
            params![vec![2u8; 16], "expression.create", "expression"]
        )
        .is_err()
    );
    apply(&mut conn, MIGRATIONS).unwrap();
    let kept: String = conn
        .query_row("SELECT action FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, "role.update");
    conn.execute(
        AUDIT,
        params![vec![2u8; 16], "expression.create", "expression"],
    )
    .unwrap();
}

fn expression(conn: &Connection, id: u8, name: &str, hash: u8) {
    conn.execute(
        "INSERT INTO expressions (community_id, expression_id, kind, name, animated, media_type, \
         sha3_256, size, width, height, created_at) \
         VALUES (x'01', ?1, 'emoji', ?2, 0, 'image/png', ?3, 10, 8, 8, 1)",
        params![vec![id; 16], name, vec![hash; 32]],
    )
    .unwrap();
}

fn trash(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM expression_trash", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn an_image_is_trashed_only_when_its_last_expression_goes() {
    let mut conn = before_0024();
    apply(&mut conn, MIGRATIONS).unwrap();
    expression(&conn, 1, "one", 9);
    expression(&conn, 2, "two", 9);
    assert!(
        conn.execute(
            "INSERT INTO expressions (community_id, expression_id, kind, name, \
        animated, media_type, sha3_256, size, width, height, created_at) VALUES (x'01', ?1, \
        'emoji', 'one', 0, 'image/png', ?2, 10, 8, 8, 1)",
            params![vec![3u8; 16], vec![8u8; 32]]
        )
        .is_err(),
        "names are unique per kind"
    );
    conn.execute(
        "DELETE FROM expressions WHERE expression_id = ?1",
        [vec![1u8; 16]],
    )
    .unwrap();
    assert_eq!(trash(&conn), 0);
    conn.execute(
        "DELETE FROM expressions WHERE expression_id = ?1",
        [vec![2u8; 16]],
    )
    .unwrap();
    assert_eq!(trash(&conn), 1);
}

#[test]
fn a_deleted_message_s_stickers_go_with_its_content() {
    let mut conn = before_0024();
    apply(&mut conn, MIGRATIONS).unwrap();
    conn.execute(
        "INSERT INTO messages (community_id, message_id, channel_id, created_seq, \
         author_member_id, content, flags, policy_rev, created_at) \
         VALUES (x'01', ?1, x'03', 1, x'04', '', 0, 1, 1)",
        [vec![2u8; 16]],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message_stickers (community_id, message_id, position, expression_id) \
         VALUES (x'01', ?1, 0, ?2)",
        params![vec![2u8; 16], vec![5u8; 16]],
    )
    .unwrap();
    conn.execute("UPDATE messages SET content = NULL, deleted_at = 2", [])
        .unwrap();
    let left: i64 = conn
        .query_row("SELECT count(*) FROM message_stickers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}
