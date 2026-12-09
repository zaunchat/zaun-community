//! A 0.6 host's database (schema version 22) upgrades through migration 0023: every attachment
//! it stored stays stored (kept), nothing lands in the trash, and the triggers still work.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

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
fn a_version_22_database_keeps_every_stored_attachment_stored() {
    let (_dir, path) = common::temp_db();
    let c = common::community_id(1);
    let author = MemberId::random().unwrap();
    let ch = ChannelId::random().unwrap();
    let m = MessageId::random().unwrap();
    let (posted, loose, coming) = (
        AttachmentId::random().unwrap(),
        AttachmentId::random().unwrap(),
        AttachmentId::random().unwrap(),
    );
    {
        let conn = at_version_22(&path);
        conn.execute_batch(&format!(
            "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
             delegation, delegation_sig, delegation_epoch, state, created_at) \
             VALUES (X'{c}', x'01', x'01', 1, x'01', x'01', 1, 'active', 0);
             INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
             nickname, state, requested_at, joined_at) \
             VALUES (X'{c}', X'{a}', x'00', zeroblob(32), 'a', 'active', 1, 1);
             INSERT INTO channels (community_id, channel_id, kind, name, position, created_at) \
             VALUES (X'{c}', X'{ch}', 'text', 'general', 0, 1);
             INSERT INTO channel_history_policies (community_id, channel_id, rev, access, \
             created_at) VALUES (X'{c}', X'{ch}', 1, 'full', 1);
             INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
             author_member_id, content, policy_rev, created_at) \
             VALUES (X'{c}', X'{ch}', X'{m}', 1, X'{a}', 'look', 1, 1);",
            c = hex(c.as_bytes()),
            a = hex(author.as_bytes()),
            ch = hex(ch.as_bytes()),
            m = hex(m.as_bytes()),
        ))
        .unwrap();
        for (id, msg, state, deadline) in [
            (posted, Some(m), "stored", None),
            (loose, None, "stored", Some(9_000_000_000_000_i64)),
            (coming, None, "receiving", Some(9_000_000_000_000_i64)),
        ] {
            conn.execute(
                "INSERT INTO attachments (community_id, attachment_id, channel_id, uploader_id, \
                 message_id, position, file_name, media_type, size, sha3_256, state, \
                 deadline_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, \
                 CASE WHEN ?5 IS NULL THEN NULL ELSE 0 END, 'a.png', 'image/png', 3, \
                 zeroblob(32), ?6, ?7, 1)",
                params![
                    c.as_bytes(),
                    id.as_bytes(),
                    ch.as_bytes(),
                    author.as_bytes(),
                    msg.map(|m| m.as_bytes().to_vec()),
                    state,
                    deadline
                ],
            )
            .unwrap();
        }
    }
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let w = Writer::open(&path).unwrap();
    assert_eq!(w.schema_version().unwrap(), i64::from(SCHEMA_VERSION));
    let conn = w.conn();
    let states: Vec<(Vec<u8>, String, Option<i64>)> = conn
        .prepare("SELECT attachment_id, state, expires_at FROM attachments ORDER BY rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let want = [
        (posted.as_bytes().to_vec(), "stored".to_owned(), None),
        (loose.as_bytes().to_vec(), "stored".to_owned(), None),
        (coming.as_bytes().to_vec(), "receiving".to_owned(), None),
    ];
    assert_eq!(states, want, "kept as they were, none expiring");
    assert_eq!(count(conn, "SELECT count(*) FROM attachment_trash"), 0);
    assert_eq!(
        count(
            conn,
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name IN \
             ('attachments_by_message', 'attachments_deadline', 'attachments_by_uploader', \
             'attachments_by_channel', 'attachments_relay_expiry')"
        ),
        5
    );
    // The triggers are back: deleting the message trashes its file.
    conn.execute(
        "UPDATE messages SET content = NULL, deleted_at = 2 WHERE message_id = ?1",
        [m.as_bytes()],
    )
    .unwrap();
    assert_eq!(count(conn, "SELECT count(*) FROM attachment_trash"), 1);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
