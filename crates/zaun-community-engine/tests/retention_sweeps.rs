//! Retention and eviction (`schema.md`, "Retention and eviction"; specification §8.2, §10.2,
//! §12): the ticker prunes the channel and member streams (with `RESYNC_REQUIRED` for older
//! cursors), messages past a channel's `max_age_s` or beyond its `max_count`, old audit
//! entries, slowmode state and expired bans.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_engine::transport::{Control, FileRef};
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MessageId};

const DAY: u64 = 24 * 3_600_000;

fn db(net: &Net) -> Connection {
    Connection::open(&net.path).unwrap()
}

fn count(net: &Net, q: &str) -> i64 {
    db(net).query_row(q, [], |r| r.get(0)).unwrap()
}

fn contents(history: &Value) -> Vec<String> {
    history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn channel_events_older_than_30_days_are_pruned_and_older_cursors_resync() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Old", 1);
    let g = Some(f.general);
    for text in ["one", "two"] {
        ok(&f
            .owner
            .call(&mut net, "message.send", g, json!({ "content": text })));
    }
    net.advance(29 * DAY);
    ok(&f
        .owner
        .call(&mut net, "message.send", g, json!({ "content": "three" })));
    net.advance(2 * DAY);
    let body = json!({ "stream": "channel", "channel_id": f.general, "after": 0, "limit": 50 });
    let old = f.members[0].call(&mut net, "sync.events", None, body);
    assert_eq!(code(&old), "RESYNC_REQUIRED");
    let body = json!({ "stream": "channel", "channel_id": f.general, "after": 2, "limit": 50 });
    let page = ok(&f.members[0].call(&mut net, "sync.events", None, body));
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert_eq!(page["events"][0]["sequence"], 3);
    assert_eq!(
        count(
            &net,
            "SELECT low_seq FROM channel_counters WHERE low_seq > 1"
        ),
        3
    );
    // History is then read from the messages, which this channel keeps.
    let hist = ok(&f.members[0].call(&mut net, "message.history", g, json!({ "limit": 10 })));
    assert_eq!(contents(&hist).len(), 3);
}

#[test]
fn the_member_journal_is_pruned_after_30_days_and_resyncs() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Journal", 1);
    ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "old" }),
    ));
    let before = count(&net, "SELECT count(*) FROM member_stream");
    assert!(before > 0);
    net.advance(31 * DAY);
    ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "new" }),
    ));
    net.advance(60_000);
    let old = f.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "member", "after": 0, "limit": 50 }),
    );
    assert_eq!(code(&old), "RESYNC_REQUIRED");
    // Only the new channel's events are left, for each member.
    assert_eq!(count(&net, "SELECT count(*) FROM member_stream"), 2);
    assert_eq!(
        count(&net, "SELECT count(*) FROM events WHERE stream = 'member'"),
        1
    );
}

#[test]
fn a_members_journal_keeps_at_most_10000_rows() {
    let mut net = Net::new();
    let f = community(&mut net, "Cap", 0);
    let c = f.genesis.community_id;
    let m = f.owner.member.unwrap();
    {
        let conn = db(&net);
        let tx = conn.unchecked_transaction().unwrap();
        let next: i64 = tx
            .query_row(
                "SELECT next_seq FROM member_counters WHERE community_id = ?1 AND member_id = ?2",
                params![c.as_bytes(), m.as_bytes()],
                |r| r.get(0),
            )
            .unwrap();
        tx.execute(
            "INSERT INTO events (community_id, stream, type, payload, created_at) \
             VALUES (?1, 'member', 'community.updated', x'7b7d', ?2)",
            params![c.as_bytes(), i64::try_from(support::T0).unwrap()],
        )
        .unwrap();
        let event = tx.last_insert_rowid();
        for seq in next..next + 10_500 {
            tx.execute(
                "INSERT INTO member_stream (community_id, member_id, member_seq, event_id) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![c.as_bytes(), m.as_bytes(), seq, event],
            )
            .unwrap();
        }
        tx.execute(
            "UPDATE member_counters SET next_seq = ?3 WHERE community_id = ?1 AND member_id = ?2",
            params![c.as_bytes(), m.as_bytes(), next + 10_500],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    net.advance(60_000);
    let kept = count(&net, "SELECT count(*) FROM member_stream");
    let (next, low): (i64, i64) = db(&net)
        .query_row(
            "SELECT next_seq, low_seq FROM member_counters WHERE member_id = ?1",
            [m.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(next - low, 10_000);
    assert_eq!(kept, 10_000);
}

fn channel_with(net: &mut Net, f: &mut support::Fixture, retention: Value) -> ChannelId {
    let made = ok(&f.owner.call(
        net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "short", "retention": retention }),
    ));
    assert_eq!(made["retention"], retention);
    serde_json::from_value(made["channel_id"].clone()).unwrap()
}

#[test]
fn messages_past_max_age_are_deleted_with_their_events() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Age", 1);
    let ch = channel_with(
        &mut net,
        &mut f,
        json!({ "max_age_s": 3600, "max_count": null }),
    );
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "fleeting" }),
    ));
    ok(&f.owner.call(
        &mut net,
        "reaction.add",
        Some(ch),
        json!({ "message_id": sent["message_id"], "emoji": "👍" }),
    ));
    // A file posted with it (stored as `message.send` would have attached it).
    let c = f.genesis.community_id;
    let file = AttachmentId::random().unwrap();
    let message = MessageId::from_b64(sent["message_id"].as_str().unwrap()).unwrap();
    db(&net)
        .execute(
            "INSERT INTO attachments (community_id, attachment_id, channel_id, uploader_id, \
             message_id, position, file_name, media_type, size, sha3_256, state, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 'a.txt', 'text/plain', 1, zeroblob(32), 'stored', 0)",
            params![
                c.as_bytes(),
                file.as_bytes(),
                ch.as_bytes(),
                f.owner.member.unwrap().as_bytes(),
                message.as_bytes()
            ],
        )
        .unwrap();
    net.advance(30 * 60_000);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "recent" }),
    ));
    net.advance(40 * 60_000);
    let hist = ok(&f.members[0].call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    assert_eq!(contents(&hist), ["recent"]);
    assert_eq!(count(&net, "SELECT count(*) FROM reactions"), 0);
    assert_eq!(count(&net, "SELECT count(*) FROM attachments"), 0);
    let removed = Control::RemoveFile(FileRef {
        community: c,
        attachment: file,
    });
    assert!(
        net.transport.controls.contains(&removed),
        "its file is removed"
    );
    // Members hear it from the host; the older events aged out with the message.
    let body = json!({ "stream": "channel", "channel_id": ch, "after": 2, "limit": 50 });
    let page = ok(&f.members[0].call(&mut net, "sync.events", None, body));
    let last = page["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["type"], "messages.bulk_deleted");
    assert_eq!(last["body"]["message_ids"], json!([sent["message_id"]]));
    assert_eq!(last["actor_id"], Value::Null);
    let all = db(&net)
        .prepare("SELECT payload FROM events")
        .unwrap()
        .query_map([], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|p| String::from_utf8(p.unwrap()).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all.contains("fleeting"));
    assert!(all.contains("recent"));
}

#[test]
fn only_the_newest_max_count_messages_are_kept() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Count", 1);
    let ch = channel_with(
        &mut net,
        &mut f,
        json!({ "max_age_s": null, "max_count": 2 }),
    );
    for text in ["a", "b", "c", "d"] {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({ "content": text }),
        ));
    }
    net.advance(60_000);
    let hist = ok(&f.members[0].call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    let mut got = contents(&hist);
    got.sort();
    assert_eq!(got, ["c", "d"]);
    let updated = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "retention": { "max_age_s": null, "max_count": 1 } }),
    ));
    assert_eq!(updated["retention"]["max_count"], 1);
    net.advance(60_000);
    let hist = ok(&f.members[0].call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    assert_eq!(contents(&hist), ["d"]);
}

#[test]
fn audit_slowmode_and_expired_bans_are_swept() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Sweep", 1);
    let g = Some(f.general);
    ok(&f
        .owner
        .call(&mut net, "channel.update", g, json!({ "slowmode_s": 10 })));
    ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "hi" })));
    assert_eq!(count(&net, "SELECT count(*) FROM slowmode_state"), 1);
    assert!(count(&net, "SELECT count(*) FROM audit_log") > 0);
    let c = f.genesis.community_id;
    let m = f.members[0].member.unwrap();
    db(&net)
        .execute(
            "INSERT INTO bans (community_id, ban_id, member_key_hash, member_id, \
             actor_member_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?4, 0, ?5)",
            params![
                c.as_bytes(),
                [7u8; 16],
                [9u8; 32],
                m.as_bytes(),
                i64::try_from(support::T0 + DAY).unwrap()
            ],
        )
        .unwrap();
    net.advance(7 * 3_600_000);
    assert_eq!(count(&net, "SELECT count(*) FROM slowmode_state"), 0);
    assert_eq!(
        count(&net, "SELECT count(*) FROM bans"),
        1,
        "not expired yet"
    );
    net.advance(DAY);
    assert_eq!(count(&net, "SELECT count(*) FROM bans"), 0);
    assert!(count(&net, "SELECT count(*) FROM audit_log") > 0);
    net.advance(180 * DAY);
    assert_eq!(count(&net, "SELECT count(*) FROM audit_log"), 0);
}
