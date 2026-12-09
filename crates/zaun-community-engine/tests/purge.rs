//! `zaun-host purge` (schema.md "Deleting a community"): every row of one community goes,
//! the others stay, and no copy is left in `host.db` or its WAL.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{bot_id, dev_policy, install, manifest, net, package};
use rusqlite::Connection;
use serde_json::json;
use support::{community, ok};
use zaun_community_engine::PurgeError;

const SECRET_TEXT: &str = "a message that must not outlive its community";

fn bytes_on_disk(db: &std::path::Path) -> Vec<u8> {
    let mut all = std::fs::read(db).unwrap();
    if let Ok(w) = std::fs::read(db.with_extension("db-wal")) {
        all.extend(w);
    }
    all
}

/// Rows naming `c`, by table, over every table with a `community_id` column.
fn rows_of(conn: &Connection, c: &[u8]) -> Vec<(String, i64)> {
    let mut stmt = conn
        .prepare(
            "SELECT m.name FROM sqlite_master m WHERE m.type = 'table' AND EXISTS \
             (SELECT 1 FROM pragma_table_info(m.name) WHERE name = 'community_id')",
        )
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|t| {
            let n: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM {t} WHERE community_id = ?1"),
                    [c],
                    |r| r.get(0),
                )
                .unwrap();
            (t, n)
        })
        .filter(|(_, n)| *n > 0)
        .collect()
}

#[test]
fn a_purge_deletes_every_row_of_one_community_and_nothing_else() {
    let (mut net, files) = net(dev_policy());
    let mut gone = community(&mut net, "gone", 2);
    let mut kept = community(&mut net, "kept", 1);
    let (g, k) = (gone.genesis.community_id, kept.genesis.community_id);
    let ch = gone.general;
    ok(&gone.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": SECRET_TEXT}),
    ));
    let p = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", 1, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut gone.owner,
        ch,
        &p,
        json!({}),
    ));
    let member = gone.members[1].member.unwrap();
    ok(&gone.owner.call(
        &mut net,
        "member.ban",
        None,
        json!({"member_id": member, "delete_messages_s": 0}),
    ));
    ok(&kept.owner.call(
        &mut net,
        "message.send",
        Some(kept.general),
        json!({"content": "still here"}),
    ));
    let raw = Connection::open(&net.path).unwrap();
    assert!(!rows_of(&raw, g.as_bytes()).is_empty());
    let kept_before = rows_of(&raw, k.as_bytes());
    // A deleted upload waits in the trash (a relay-only one with its sealed description).
    raw.execute(
        "INSERT INTO attachment_trash (community_id, attachment_id) VALUES (?1, ?2)",
        rusqlite::params![g.as_bytes(), [8u8; 16]],
    )
    .unwrap();
    let mut files_of: Vec<Vec<u8>> = raw
        .prepare(
            "SELECT attachment_id FROM attachments WHERE community_id = ?1 \
             UNION SELECT attachment_id FROM attachment_trash WHERE community_id = ?1",
        )
        .unwrap()
        .query_map([g.as_bytes()], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    files_of.sort();
    assert!(!files_of.is_empty(), "{files_of:?}");

    let summary = net.engine.purge_community(g).unwrap();
    assert_eq!(summary.bots, [bot_id(&card)]);
    // Their uploads are the caller's to forget at the transport.
    let mut named: Vec<Vec<u8>> = summary
        .attachments
        .iter()
        .map(|a| a.as_bytes().to_vec())
        .collect();
    named.sort();
    assert_eq!(named, files_of);
    assert!(summary.compacted);
    assert!(summary.rows > 20, "{summary:?}");
    assert_eq!(
        rows_of(&raw, g.as_bytes()),
        [],
        "rows of the purged community"
    );
    assert_eq!(
        rows_of(&raw, k.as_bytes()),
        kept_before,
        "the other community"
    );
    let orphans: i64 = raw
        .query_row(
            "SELECT count(*) FROM outbox WHERE event_id NOT IN (SELECT event_id FROM events)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
    let broken: i64 = raw
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(broken, 0);
    drop(raw);
    assert!(
        !bytes_on_disk(&net.path)
            .windows(SECRET_TEXT.len())
            .any(|w| w == SECRET_TEXT.as_bytes()),
        "the text is gone from host.db and its WAL"
    );
    // The other community still works; the purged one is unknown.
    ok(&kept.owner.call(
        &mut net,
        "message.send",
        Some(kept.general),
        json!({"content": "after"}),
    ));
    assert!(matches!(
        net.engine.purge_community(g),
        Err(PurgeError::NotFound)
    ));
    net.engine.compact().unwrap();
}
