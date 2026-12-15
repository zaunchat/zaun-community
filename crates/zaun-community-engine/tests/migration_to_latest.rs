//! A database from before migration 0023 (schema version 22) upgrades straight to the newest
//! schema, one migration after another: 0023's relay-only attachments keep its stored file,
//! 0024's audit log keeps its rows and takes the `expression` target, and 0025 indexes its
//! messages; the triggers of all three then work together on the same rows, and 0028's
//! avatars share the expression images' trash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::os::unix::fs::PermissionsExt;

use rusqlite::{Connection, params};
use zaun_community_engine::db::{MIGRATIONS, SCHEMA_VERSION, Writer};
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MemberId, MessageId};

fn at_version_22(path: &std::path::Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let tx = conn.transaction().unwrap();
    for m in MIGRATIONS.iter().filter(|m| m.version <= 22) {
        tx.execute_batch(m.sql).unwrap();
    }
    tx.pragma_update(None, "user_version", 22).unwrap();
    tx.commit().unwrap();
    conn
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_version_22_database_migrates_through_0023_0024_and_0025() {
    assert_eq!(SCHEMA_VERSION, 34);
    let (_dir, path) = common::temp_db();
    let c = common::community_id(1);
    let author = MemberId::random().unwrap();
    let ch = ChannelId::random().unwrap();
    let (m, file) = (
        MessageId::random().unwrap(),
        AttachmentId::random().unwrap(),
    );
    {
        let conn = at_version_22(&path);
        let (c, a, ch, m) = (c.as_bytes(), author.as_bytes(), ch.as_bytes(), m.as_bytes());
        conn.execute(
            "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
             delegation, delegation_sig, delegation_epoch, state, created_at) \
             VALUES (?1, x'01', x'01', 1, x'01', x'01', 1, 'active', 0)",
            params![c],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
             nickname, state, requested_at, joined_at) \
             VALUES (?1, ?2, x'00', zeroblob(32), 'a', 'active', 1, 1)",
            params![c, a],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO channels (community_id, channel_id, kind, name, position, created_at) \
             VALUES (?1, ?2, 'text', 'general', 0, 1)",
            params![c, ch],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO channel_history_policies (community_id, channel_id, rev, access, \
             created_at) VALUES (?1, ?2, 1, 'full', 1)",
            params![c, ch],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
             author_member_id, content, policy_rev, created_at) \
             VALUES (?1, ?2, ?3, 1, ?4, 'an aardvark picture', 1, 1)",
            params![c, ch, m, a],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO attachments (community_id, attachment_id, channel_id, uploader_id, \
             message_id, position, file_name, media_type, size, sha3_256, state, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 'a.png', 'image/png', 3, zeroblob(32), 'stored', 1)",
            params![c, file.as_bytes(), ch, a, m],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
             target_kind, created_at) VALUES (zeroblob(16), ?1, ?2, 'role.update', 'role', 1)",
            params![c, a],
        )
        .unwrap();
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let w = Writer::open(&path).unwrap();
    assert_eq!(w.schema_version().unwrap(), 34);
    let conn = w.conn();
    // 0026: `expressions` no longer requires a sticker's tag, and keeps its index and trigger.
    let table: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'expressions'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!table.contains("tag IS NOT NULL"), "{table}");
    for (kind, name) in [
        ("index", "expressions_by_hash"),
        ("trigger", "expressions_trash"),
    ] {
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = ?1 AND name = ?2",
                [kind, name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{kind} {name}");
    }
    // 0023: the stored file stays kept, with no expiry.
    let (state, expires): (String, Option<i64>) = conn
        .query_row("SELECT state, expires_at FROM attachments", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((state.as_str(), expires), ("stored", None));
    // 0024: the audit row survived the rebuild, and an expression can be named.
    assert_eq!(count(conn, "SELECT count(*) FROM audit_log"), 1);
    conn.execute(
        "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, target_kind, \
         created_at) VALUES (x'01010101010101010101010101010101', ?1, ?2, 'expression.create', \
         'expression', 2)",
        params![c.as_bytes(), author.as_bytes()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message_stickers (community_id, message_id, position, expression_id) \
         VALUES (?1, ?2, 0, zeroblob(16))",
        params![c.as_bytes(), m.as_bytes()],
    )
    .unwrap();
    // 0027: the message can be pinned.
    conn.execute(
        "INSERT INTO message_pins (community_id, channel_id, message_id, pinned_at, pinned_by) \
         VALUES (?1, ?2, ?3, 2, ?4)",
        params![c.as_bytes(), ch.as_bytes(), m.as_bytes(), author.as_bytes()],
    )
    .unwrap();
    // 0025: the message stored before is in the index.
    let hits = "SELECT count(*) FROM message_fts WHERE message_fts MATCH 'aardvark'";
    assert_eq!(count(conn, hits), 1);
    // Deleting the message fires every migration's trigger: the file goes to the trash, the
    // stickers and the pin go, and its words leave the index.
    conn.execute(
        "UPDATE messages SET content = NULL, deleted_at = 2 WHERE message_id = ?1",
        [m.as_bytes()],
    )
    .unwrap();
    assert_eq!(count(conn, "SELECT count(*) FROM attachments"), 0);
    assert_eq!(count(conn, "SELECT count(*) FROM attachment_trash"), 1);
    assert_eq!(count(conn, "SELECT count(*) FROM message_stickers"), 0);
    assert_eq!(count(conn, "SELECT count(*) FROM message_pins"), 0);
    assert_eq!(count(conn, hits), 0);
    assert_eq!(count(conn, "SELECT count(*) FROM message_search"), 0);
    // 0028: an image an expression and an avatar share goes to the trash only after both.
    let (shared, img) = ("x'".to_owned() + &"07".repeat(32) + "'", "'image/png'");
    conn.execute(
        &format!(
            "INSERT INTO expressions (community_id, expression_id, kind, name, animated, \
             media_type, sha3_256, size, width, height, created_at) \
             VALUES (?1, zeroblob(16), 'emoji', 'face', 0, {img}, {shared}, 1, 8, 8, 1)"
        ),
        [c.as_bytes()],
    )
    .unwrap();
    conn.execute(
        &format!(
            "INSERT INTO member_avatars (community_id, member_id, sha3_256, media_type, \
             animated, size, width, height, updated_at) \
             VALUES (?1, ?2, {shared}, {img}, 0, 1, 64, 64, 1)"
        ),
        params![c.as_bytes(), author.as_bytes()],
    )
    .unwrap();
    let trash = "SELECT count(*) FROM expression_trash";
    let before = count(conn, trash);
    conn.execute("DELETE FROM expressions", []).unwrap();
    assert_eq!(count(conn, trash), before, "the avatar still uses it");
    conn.execute("DELETE FROM member_avatars", []).unwrap();
    assert_eq!(count(conn, trash), before + 1);
    // 0034: a banner and a community picture sharing an image trash it after both.
    conn.execute("DELETE FROM expression_trash", []).unwrap();
    conn.execute(
        &format!(
            "INSERT INTO member_banners (community_id, member_id, sha3_256, media_type, \
             animated, size, width, height, focus, updated_at) \
             VALUES (?1, ?2, {shared}, {img}, 0, 1, 900, 300, 40, 1)"
        ),
        params![c.as_bytes(), author.as_bytes()],
    )
    .unwrap();
    conn.execute(
        &format!(
            "INSERT INTO community_pictures (community_id, slot, sha3_256, media_type, \
             animated, size, width, height, updated_at) \
             VALUES (?1, 'icon', {shared}, {img}, 0, 1, 64, 64, 1)"
        ),
        [c.as_bytes()],
    )
    .unwrap();
    conn.execute("DELETE FROM member_banners", []).unwrap();
    assert_eq!(count(conn, trash), 0, "the icon still uses it");
    conn.execute("DELETE FROM community_pictures", []).unwrap();
    assert_eq!(count(conn, trash), 1);
    // A focus belongs to a banner only.
    assert!(
        conn.execute(
            "INSERT INTO community_pictures (community_id, slot, sha3_256, media_type, \
             animated, size, width, height, focus, updated_at) \
             VALUES (?1, 'icon', zeroblob(32), 'image/png', 0, 1, 64, 64, 50, 1)",
            [c.as_bytes()],
        )
        .is_err()
    );
}
