//! Deleted and edited-away words leave the search index and the disk (specification §8.5,
//! §9.2; migration 0025): every path that deletes or rewrites a message takes its terms out
//! of `message_fts` in the same transaction, and after the next retention pass no byte of
//! them is left in `host.db` or its WAL.
//!
//! The index keeps terms prefix-compressed, so the checks look for a token's tail (all but its
//! first letters), and first prove the index holds that tail while the message lives.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::search_kit;
use crate::support;

use rusqlite::Connection;
use search_kit::{find, on_disk, post};
use serde_json::json;
use support::{Fixture, Net, community, ok};

/// A token no other word shares more than its first four letters with, and the tail after
/// them, which the index stores whole whatever term precedes it.
fn token(i: usize) -> (String, String) {
    let t = format!(
        "qvzx{}jwkpyu{i}",
        ["ab", "cd", "ef", "gh", "ij", "kl", "mn"][i % 7]
    );
    let tail = t[4..].to_owned();
    (t, tail)
}

/// Whether the index's own tables (`message_fts_data` leaves, `message_fts_idx` terms) hold
/// `tail`.
fn in_index(net: &Net, tail: &str) -> bool {
    let conn = Connection::open(&net.path).unwrap();
    let mut blobs: Vec<u8> = Vec::new();
    let mut stmt = conn.prepare("SELECT block FROM message_fts_data").unwrap();
    for b in stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)).unwrap() {
        blobs.extend(b.unwrap());
    }
    let mut stmt = conn.prepare("SELECT term FROM message_fts_idx").unwrap();
    for t in stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)).unwrap() {
        blobs.extend(t.unwrap());
    }
    blobs.windows(tail.len()).any(|w| w == tail.as_bytes())
}

/// The index is consistent (FTS5 `integrity-check`).
fn index_is_sound(net: &Net) {
    let conn = Connection::open(&net.path).unwrap();
    conn.execute(
        "INSERT INTO message_fts (message_fts, rank) VALUES ('integrity-check', 0)",
        [],
    )
    .unwrap();
}

/// Posts `token(i)` as member 0 in `ch`; it is indexed and on disk.
fn posted(
    net: &mut Net,
    f: &mut Fixture,
    ch: zaun_community_protocol::ids::ChannelId,
    i: usize,
) -> serde_json::Value {
    let (t, tail) = token(i);
    let id = post(net, &mut f.members[0], ch, &format!("note {t} end"));
    assert!(
        in_index(net, &tail),
        "the index holds {tail} while the message lives"
    );
    assert_eq!(find(net, &mut f.owner, &t).1, 1);
    json!(id)
}

/// After the next retention pass: not found, not in the index, not on disk.
fn gone(net: &mut Net, f: &mut Fixture, i: usize) {
    let (t, tail) = token(i);
    assert_eq!(find(net, &mut f.owner, &t).1, 0, "{t} is still found");
    assert!(!in_index(net, &tail), "{tail} is still in the index");
    net.advance(60_000);
    assert!(!on_disk(net, &tail), "{tail} is still on disk");
}

#[test]
fn deletions_edits_and_bans_take_the_words_off_the_disk() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Redact", 2);
    let g = f.general;
    let own = posted(&mut net, &mut f, g, 0);
    ok(&f.members[0].call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": own }),
    ));
    gone(&mut net, &mut f, 0);
    let modded = posted(&mut net, &mut f, g, 1);
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": modded }),
    ));
    gone(&mut net, &mut f, 1);
    let edited = posted(&mut net, &mut f, g, 2);
    let edit = json!({ "message_id": edited, "content": "a clean rewrite" });
    ok(&f.members[0].call(&mut net, "message.edit", Some(g), edit));
    gone(&mut net, &mut f, 2);
    assert_eq!(
        find(&mut net, &mut f.owner, "rewrite").1,
        1,
        "the new text is found"
    );
    posted(&mut net, &mut f, g, 3);
    let ban = json!({ "member_id": f.members[0].member, "delete_messages_s": 3600 });
    ok(&f.owner.call(&mut net, "member.ban", None, ban));
    gone(&mut net, &mut f, 3);
    index_is_sound(&net);
}

#[test]
fn retention_and_channel_deletion_take_the_words_off_the_disk() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Sweep", 1);
    let make = |net: &mut Net, f: &mut Fixture, name: &str, retention: serde_json::Value| {
        let body = json!({ "kind": { "t": "text" }, "name": name, "retention": retention });
        let made = ok(&f.owner.call(net, "channel.create", None, body));
        serde_json::from_value(made["channel_id"].clone()).unwrap()
    };
    let aged = make(
        &mut net,
        &mut f,
        "aged",
        json!({ "max_age_s": 30, "max_count": null }),
    );
    let counted = make(
        &mut net,
        &mut f,
        "counted",
        json!({ "max_age_s": null, "max_count": 1 }),
    );
    let doomed = make(
        &mut net,
        &mut f,
        "doomed",
        json!({ "max_age_s": null, "max_count": null }),
    );
    posted(&mut net, &mut f, aged, 4);
    posted(&mut net, &mut f, counted, 5);
    post(&mut net, &mut f.members[0], counted, "the newest one stays");
    posted(&mut net, &mut f, doomed, 6);
    let delete = f
        .owner
        .call(&mut net, "channel.delete", Some(doomed), json!({}));
    ok(&delete);
    // One pass deletes the aged and the counted ones; then each is checked.
    net.advance(60_000);
    for i in [4, 5, 6] {
        gone(&mut net, &mut f, i);
    }
    assert_eq!(find(&mut net, &mut f.owner, "newest").1, 1);
    index_is_sound(&net);
}

#[test]
fn a_purged_community_leaves_no_word_behind() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Purged", 1);
    let mut kept = community(&mut net, "Kept", 0);
    let g = f.general;
    posted(&mut net, &mut f, g, 0);
    post(&mut net, &mut kept.owner, kept.general, "a survivor");
    net.engine.purge_community(f.genesis.community_id).unwrap();
    let (_, tail) = token(0);
    assert!(!in_index(&net, &tail));
    assert!(!on_disk(&net, &tail));
    assert_eq!(find(&mut net, &mut kept.owner, "survivor").1, 1);
    index_is_sound(&net);
}
