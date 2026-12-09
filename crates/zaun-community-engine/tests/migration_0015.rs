//! A 0.4 host's database (schema version 14) upgrades to migration 0015: deleted and edited
//! messages' events are redacted and get their subject ids, events of deleted channels and
//! stored `invite.create` links go, and the new indexes exist.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use zaun_community_engine::db::{MIGRATIONS, SCHEMA_VERSION, Writer};
use zaun_community_engine::repo::message_events;
use zaun_community_protocol::ids::{ChannelId, MemberId, MessageId};

fn at_version_14(path: &std::path::Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let tx = conn.transaction().unwrap();
    for m in MIGRATIONS.iter().filter(|m| m.version <= 14) {
        tx.execute_batch(m.sql).unwrap();
    }
    tx.pragma_update(None, "user_version", 14).unwrap();
    tx.commit().unwrap();
    conn
}

fn message_event(kind: &str, m: MessageId, content: &str) -> String {
    let body = match kind {
        "message.created" => json!({ "message_id": m, "author_id": "x", "content": content,
            "reply_to": null, "mentions": { "everyone": false, "members": [], "roles": [] },
            "attachments": [] }),
        "message.updated" => json!({ "message_id": m, "content": content, "edited_at": 2 }),
        _ => json!({ "message_id": m }),
    };
    json!({ "v": 1, "type": kind, "stream": "channel", "timestamp": 1, "body": body }).to_string()
}

#[test]
fn a_version_14_database_upgrades_and_redacts_its_history() {
    let (_dir, path) = common::temp_db();
    let c = common::community_id(1);
    let author = MemberId::random().unwrap();
    let live = ChannelId::random().unwrap();
    let gone_channel = ChannelId::random().unwrap();
    let (kept, deleted) = (MessageId::random().unwrap(), MessageId::random().unwrap());
    let damaged = MessageId::random().unwrap();
    {
        let conn = at_version_14(&path);
        conn.execute(
            "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
             delegation, delegation_sig, delegation_epoch, state, created_at) \
             VALUES (?1, x'01', x'01', 1, x'01', x'01', 1, 'active', 0)",
            params![c.as_bytes()],
        )
        .unwrap();
        // Raw SQL: the repo's insert writes columns later migrations add.
        conn.execute(
            "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
             nickname, state, requested_at, joined_at) \
             VALUES (?1, ?2, x'00', zeroblob(32), 'a', 'active', 1, 1)",
            params![c.as_bytes(), author.as_bytes()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO channels (community_id, channel_id, kind, name, position, created_at) \
             VALUES (?1, ?2, 'text', 'general', 0, 1)",
            params![c.as_bytes(), live.as_bytes()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO channel_history_policies (community_id, channel_id, rev, access, \
             created_at) VALUES (?1, ?2, 1, 'full', 1)",
            params![c.as_bytes(), live.as_bytes()],
        )
        .unwrap();
        let rows = [
            (kept, 1, Some("new words"), Some(2), None),
            (deleted, 2, None, None, Some(3)),
        ];
        for (m, seq, content, edited, deleted_at) in rows {
            conn.execute(
                "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
                 author_member_id, content, policy_rev, created_at, edited_at, deleted_at, \
                 wire_flags, interaction_metadata) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, 1, ?7, ?8, 64, \
                 CASE WHEN ?8 IS NULL THEN NULL ELSE '{}' END)",
                params![
                    c.as_bytes(),
                    live.as_bytes(),
                    m.as_bytes(),
                    seq,
                    author.as_bytes(),
                    content,
                    edited,
                    deleted_at
                ],
            )
            .unwrap();
        }
        // An edited message whose stored interaction does not decode.
        conn.execute(
            "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
             author_member_id, content, policy_rev, created_at, edited_at, \
             interaction_metadata) VALUES (?1, ?2, ?3, 5, ?4, 'damaged words', 1, 1, 2, '{}')",
            params![
                c.as_bytes(),
                live.as_bytes(),
                damaged.as_bytes(),
                author.as_bytes()
            ],
        )
        .unwrap();
        let events = [
            (live, 1, "message.created", kept, "old words"),
            (live, 5, "message.created", damaged, "damaged words"),
            (live, 2, "message.created", deleted, "regretted words"),
            (live, 3, "message.updated", kept, "new words"),
            (live, 4, "message.deleted", deleted, ""),
            (
                gone_channel,
                1,
                "message.created",
                deleted,
                "words in a deleted channel",
            ),
        ];
        for (ch, seq, kind, m, text) in events {
            conn.execute(
                "INSERT INTO events (community_id, stream, channel_id, channel_seq, type, \
                 payload, created_at) VALUES (?1, 'channel', ?2, ?3, ?4, ?5, 1)",
                params![
                    c.as_bytes(),
                    ch.as_bytes(),
                    seq,
                    kind,
                    message_event(kind, m, text).into_bytes()
                ],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO idempotency (community_id, member_id, request_id, command, body_hash, \
             response, created_at, expires_at) \
             VALUES (?1, ?2, zeroblob(16), 'invite.create', zeroblob(32), ?3, 1, 9e15)",
            params![
                c.as_bytes(),
                author.as_bytes(),
                br#"{"ok":true,"body":{"link":"zaun://join/secret"}}"#.to_vec()
            ],
        )
        .unwrap();
    }
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut w = Writer::open(&path).unwrap();
    assert_eq!(w.schema_version().unwrap(), i64::from(SCHEMA_VERSION));
    let skipped = w.transaction(|tx| message_events::backfill(tx)).unwrap();
    assert_eq!(skipped, Some(1), "the damaged row is reported, not fatal");
    let again = w.transaction(|tx| message_events::backfill(tx)).unwrap();
    assert_eq!(again, None, "once");

    let conn = w.conn();
    let mut stmt = conn
        .prepare("SELECT channel_seq, type, payload, subject_id FROM events ORDER BY channel_seq")
        .unwrap();
    let rows: Vec<(i64, String, Value, Vec<u8>)> = stmt
        .query_map([], |r| {
            let payload: Vec<u8> = r.get(2)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                serde_json::from_slice(&payload).unwrap(),
                r.get(3)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(rows.len(), 5, "the deleted channel's event is gone");
    let kinds: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "message.created",
            "message.deleted",
            "message.updated",
            "message.deleted",
            "message.created"
        ]
    );
    assert_eq!(rows[0].2["body"]["content"], "new words");
    assert_eq!(rows[1].2["body"], json!({ "message_id": deleted }));
    assert_eq!(rows[1].2["type"], "message.deleted");
    for (_, _, _, subject) in &rows {
        assert_eq!(subject.len(), 16);
    }
    assert_eq!(rows[0].3, kept.as_bytes());
    let (flags, metadata): (i64, Option<String>) = conn
        .query_row(
            "SELECT wire_flags, interaction_metadata FROM messages WHERE message_id = ?1",
            [deleted.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((flags, metadata), (0, None));
    let records: i64 = conn
        .query_row("SELECT count(*) FROM idempotency", [], |r| r.get(0))
        .unwrap();
    assert_eq!(records, 0, "the stored link is gone");
}
