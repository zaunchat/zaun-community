//! A database of schema version 22 upgrades through migration 0025: every live message stored
//! before gets a doc in time order and its text in the search index, in batches; deleted
//! messages get neither.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::os::unix::fs::PermissionsExt;

use rusqlite::{Connection, params};
use zaun_community_engine::db::{MIGRATIONS, Writer};
use zaun_community_protocol::ids::{ChannelId, MemberId, MessageId};

/// More than two backfill batches.
const MESSAGES: u64 = 12_345;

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

fn seed(conn: &mut Connection) {
    let c = common::community_id(1);
    let (author, ch) = (MemberId::random().unwrap(), ChannelId::random().unwrap());
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
         delegation, delegation_sig, delegation_epoch, state, created_at) \
         VALUES (?1, x'01', x'01', 1, x'01', x'01', 1, 'active', 0)",
        params![c.as_bytes()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
         nickname, state, requested_at, joined_at) \
         VALUES (?1, ?2, x'00', zeroblob(32), 'a', 'active', 1, 1)",
        params![c.as_bytes(), author.as_bytes()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO channels (community_id, channel_id, kind, name, position, created_at) \
         VALUES (?1, ?2, 'text', 'general', 0, 1)",
        params![c.as_bytes(), ch.as_bytes()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO channel_history_policies (community_id, channel_id, rev, access, \
         created_at) VALUES (?1, ?2, 1, 'full', 1)",
        params![c.as_bytes(), ch.as_bytes()],
    )
    .unwrap();
    let mut insert = tx
        .prepare(
            "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
             author_member_id, content, policy_rev, created_at, deleted_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)",
        )
        .unwrap();
    // Inserted newest first, two per millisecond: the docs must still follow time.
    for seq in (1..=MESSAGES).rev() {
        let gone = seq % 1_000 == 0;
        let content = (!gone).then(|| format!("message number {seq} word{}", seq % 7));
        insert
            .execute(params![
                c.as_bytes(),
                ch.as_bytes(),
                MessageId::random().unwrap().as_bytes(),
                seq as i64,
                author.as_bytes(),
                content,
                1_000 + (seq / 2) as i64,
                gone.then_some(5_i64),
            ])
            .unwrap();
    }
    drop(insert);
    tx.commit().unwrap();
}

#[test]
fn a_version_22_database_indexes_its_live_messages_in_time_order() {
    let (_dir, path) = common::temp_db();
    seed(&mut at_version_22(&path));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let w = Writer::open(&path).unwrap();
    let conn = w.conn();
    let live = MESSAGES - MESSAGES / 1_000;
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT count(*) FROM message_search") as u64, live);
    let hits = "SELECT count(*) FROM message_fts WHERE message_fts MATCH 'number'";
    assert_eq!(count(hits) as u64, live, "every live message is indexed");
    let threes = (1..=MESSAGES)
        .filter(|s| s % 1_000 != 0 && s % 7 == 3)
        .count();
    let word3 = "SELECT count(*) FROM message_fts WHERE message_fts MATCH 'word3'";
    assert_eq!(count(word3) as usize, threes);
    // Doc order is (created_at, created_seq) order: no message comes before an older one.
    let out_of_order = "SELECT count(*) FROM (SELECT m.created_at AS t, m.created_seq AS q, \
        lag(m.created_at) OVER (ORDER BY s.doc) AS pt, lag(m.created_seq) OVER (ORDER BY s.doc) AS pq \
        FROM message_search s JOIN messages m USING (community_id, message_id)) \
        WHERE t < pt OR (t = pt AND q < pq)";
    assert_eq!(count(out_of_order), 0);
    let shifted = "SELECT count(*) FROM message_search s JOIN messages m USING (community_id, message_id) \
        WHERE s.doc >> 20 != m.created_at";
    assert_eq!(
        count(shifted),
        0,
        "a doc's high bits are its message's time"
    );
    conn.execute(
        "INSERT INTO message_fts (message_fts, rank) VALUES ('integrity-check', 0)",
        [],
    )
    .unwrap();
}
