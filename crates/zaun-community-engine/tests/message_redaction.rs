//! Deleted and edited text leaves the event log (specification §9.2, §10; migration 0015):
//! a member catching up after a deletion, an edit or a ban's purge reads no old text, and
//! neither does an export.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::io::{self, Read};

use serde_json::{Value, json};
use support::{Client, Fixture, Net, community, ok};
use zaun_community_engine::export::{FileSource, RecordSink};
use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::ids::ChannelId;

/// Every event of `ch` from the start, as `who` reads it with `sync.events`.
fn channel_events(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<Value> {
    let body = json!({ "stream": "channel", "channel_id": ch, "after": 0, "limit": 200 });
    let page = ok(&who.call(net, "sync.events", None, body));
    assert_eq!(page["has_more"], false);
    page["events"].as_array().unwrap().clone()
}

/// The channel's events as `sync.resume` returns them from the start.
fn resumed_events(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<Value> {
    let body = json!({ "member_after": 0, "channels": [{ "channel_id": ch, "after": 0 }] });
    let resp = ok(&who.call(net, "sync.resume", None, body));
    resp["channels"][0]["events"].as_array().unwrap().clone()
}

fn send(net: &mut Net, who: &mut Client, ch: ChannelId, content: &str) -> Value {
    ok(&who.call(net, "message.send", Some(ch), json!({ "content": content })))["message_id"]
        .clone()
}

fn assert_no_text(events: &[Value], gone: &[&str]) {
    let all = serde_json::to_string(events).unwrap();
    for text in gone {
        assert!(!all.contains(text), "{text:?} is still in {all}");
    }
}

/// A community where member 0 posted, edited and deleted, and the owner deleted one more.
fn edited_and_deleted() -> (Net, Fixture) {
    let mut net = Net::new();
    let mut f = community(&mut net, "Redaction", 2);
    let g = f.general;
    let kept = send(&mut net, &mut f.members[0], g, "first draft of a thought");
    send(&mut net, &mut f.members[0], g, "keep this one");
    let gone = send(
        &mut net,
        &mut f.members[0],
        g,
        "my home address is 1 Elm St",
    );
    let modded = send(&mut net, &mut f.members[0], g, "something rude");
    for text in ["second draft", "final wording"] {
        ok(&f.members[0].call(
            &mut net,
            "message.edit",
            Some(g),
            json!({ "message_id": kept, "content": text }),
        ));
    }
    ok(&f.members[0].call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": gone }),
    ));
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": modded }),
    ));
    (net, f)
}

const GONE: &[&str] = &[
    "first draft of a thought",
    "second draft",
    "1 Elm St",
    "something rude",
];

#[test]
fn catching_up_after_a_deletion_or_an_edit_shows_no_old_text() {
    let (mut net, mut f) = edited_and_deleted();
    let g = f.general;
    let events = channel_events(&mut net, &mut f.members[1], g);
    // Sequences stay gapless: every event is still there, rewritten.
    let seqs: Vec<u64> = events
        .iter()
        .map(|e| e["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, (1..=8).collect::<Vec<_>>());
    assert_no_text(&events, GONE);
    let texts: Vec<&str> = events
        .iter()
        .filter_map(|e| e["body"]["content"].as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "final wording",
            "keep this one",
            "final wording",
            "final wording"
        ],
        "created, the kept message, then both edits carry the last version"
    );
    // The deleted messages' `message.created` became `message.deleted` at its sequence.
    let kinds: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "message.created",
            "message.created",
            "message.deleted",
            "message.deleted",
            "message.updated",
            "message.updated",
            "message.deleted",
            "message.deleted",
        ]
    );
    assert_eq!(events[2]["actor_id"], json!(f.members[0].member));
    assert_eq!(events[2]["body"].as_object().unwrap().len(), 1);
    let resumed = resumed_events(&mut net, &mut f.owner, g);
    assert!(!resumed.is_empty());
    assert_no_text(&resumed, GONE);
}

#[test]
fn a_bans_purge_leaves_no_text_to_catch_up_on() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Purge", 2);
    let g = f.general;
    send(&mut net, &mut f.members[0], g, "buy cheap pills here");
    send(&mut net, &mut f.members[0], g, "and here too");
    let body = json!({ "member_id": f.members[0].member, "delete_messages_s": 3600 });
    ok(&f.owner.call(&mut net, "member.ban", None, body));
    let events = channel_events(&mut net, &mut f.members[1], g);
    assert_no_text(&events, &["cheap pills", "here too"]);
    let kinds: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "message.deleted",
            "message.deleted",
            "messages.bulk_deleted"
        ]
    );
}

#[derive(Default)]
struct Bundle(Vec<u8>);

impl RecordSink for Bundle {
    fn chunk(&mut self, record: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(record);
        Ok(())
    }
    fn manifest(&mut self, record: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(record);
        Ok(())
    }
}

struct NoFiles;

impl FileSource for NoFiles {
    fn size(&mut self, _: FileRef) -> io::Result<Option<u64>> {
        Ok(None)
    }
    fn open(&mut self, _: FileRef) -> io::Result<Box<dyn Read + '_>> {
        Err(io::ErrorKind::NotFound.into())
    }
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn an_export_carries_no_deleted_or_replaced_text() {
    let (mut net, f) = edited_and_deleted();
    let mut bundle = Bundle::default();
    net.engine
        .export_community(f.genesis.community_id, &mut NoFiles, &mut bundle)
        .unwrap();
    assert!(
        contains(&bundle.0, "final wording"),
        "the bundle is readable"
    );
    for text in GONE {
        assert!(!contains(&bundle.0, text), "{text:?} is in the bundle");
    }
}

#[test]
fn deleting_a_channel_deletes_its_events() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Channels", 0);
    let made = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "doomed" }),
    ));
    let ch: ChannelId = serde_json::from_value(made["channel_id"].clone()).unwrap();
    send(&mut net, &mut f.owner, ch, "words in a doomed channel");
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(ch), json!({})));
    let left: i64 = rusqlite::Connection::open(&net.path)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM events WHERE channel_id = ?1",
            [ch.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn the_first_start_after_migration_0015_redacts_older_deletions_and_edits() {
    let (mut net, f) = edited_and_deleted();
    let c = f.genesis.community_id;
    // Make the log look as a 0.4 host left it: the original payloads, no subject ids.
    {
        let conn = rusqlite::Connection::open(&net.path).unwrap();
        let originals = [
            (1, "message.created", "first draft of a thought"),
            (3, "message.created", "my home address is 1 Elm St"),
            (5, "message.updated", "second draft"),
        ];
        for (seq, kind, text) in originals {
            let payload: Vec<u8> = conn
                .query_row(
                    "SELECT payload FROM events WHERE channel_id = ?1 AND channel_seq = ?2",
                    rusqlite::params![f.general.as_bytes(), seq],
                    |r| r.get(0),
                )
                .unwrap();
            let mut env: Value = serde_json::from_slice(&payload).unwrap();
            env["type"] = json!(kind);
            env["body"]["content"] = json!(text);
            conn.execute(
                "UPDATE events SET type = ?3, payload = ?4 \
                 WHERE channel_id = ?1 AND channel_seq = ?2",
                rusqlite::params![
                    f.general.as_bytes(),
                    seq,
                    kind,
                    serde_json::to_vec(&env).unwrap()
                ],
            )
            .unwrap();
        }
        conn.execute("UPDATE events SET subject_id = NULL", [])
            .unwrap();
        conn.execute(
            "INSERT INTO host_meta (k, v) VALUES ('backfill.message_events', x'01')",
            [],
        )
        .unwrap();
    }
    net.restart();
    let conn = rusqlite::Connection::open(&net.path).unwrap();
    let mut stmt = conn
        .prepare("SELECT payload FROM events WHERE community_id = ?1")
        .unwrap();
    let all: Vec<String> = stmt
        .query_map([c.as_bytes()], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|p| String::from_utf8(p.unwrap()).unwrap())
        .collect();
    for text in GONE {
        assert!(!all.iter().any(|p| p.contains(text)), "{text:?} survived");
    }
    let unset: i64 = conn
        .query_row(
            "SELECT count(*) FROM events WHERE type LIKE 'message.%' AND subject_id IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unset, 0);
    let asked: i64 = conn
        .query_row(
            "SELECT count(*) FROM host_meta WHERE k LIKE 'backfill.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(asked, 0, "the pass runs once");
}

#[test]
fn a_messages_events_are_found_through_their_index() {
    let net = Net::new();
    let conn = rusqlite::Connection::open(&net.path).unwrap();
    let plan: String = conn
        .query_row(
            "EXPLAIN QUERY PLAN SELECT event_id, type, payload FROM events \
             WHERE community_id = ?1 AND subject_id = ?2 \
             AND type IN ('message.created', 'message.updated')",
            [[1u8; 32].as_slice(), [2u8; 16].as_slice()],
            |r| r.get(3),
        )
        .unwrap();
    assert!(plan.contains("events_by_subject"), "{plan}");
}

#[test]
fn the_next_retention_pass_leaves_no_deleted_text_on_disk() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Disk", 1);
    let g = f.general;
    let id = send(
        &mut net,
        &mut f.members[0],
        g,
        "a confession nobody should keep",
    );
    ok(&f.members[0].call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": id }),
    ));
    let wal = net.path.with_extension("db-wal");
    let needle = "a confession nobody should keep";
    let on_disk = |p: &std::path::Path| std::fs::read(p).map(|b| contains(&b, needle));
    assert!(
        on_disk(&wal).unwrap(),
        "the log holds the text before the pass"
    );
    net.advance(60_000);
    assert_eq!(
        std::fs::metadata(&wal).unwrap().len(),
        0,
        "the log is truncated"
    );
    assert!(!on_disk(&net.path).unwrap(), "secure_delete overwrote it");
}
