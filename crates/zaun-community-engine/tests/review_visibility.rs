//! A refused post or edit is never visible (§8.13 "Review"): not in history, sync or live
//! events, to anyone, members who join later included; nothing of it is stored.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::review_kit;
use crate::support;

use review_kit::{history, one_review, post, send, setup, verdict};
use serde_json::{Value, json};
use support::{Client, Net, invite, ok};
use zaun_community_engine::review::Verdict;
use zaun_community_protocol::ids::{ChannelId, RequestId};

const SECRET: &str = "the refused secret words";

/// Every event and sync page `who` can read about `ch`, as one text.
fn everything(net: &mut Net, who: &mut Client, ch: ChannelId) -> String {
    who.pull(net);
    let events: Vec<Value> = who.events.clone();
    let stream = ok(&who.call(
        net,
        "sync.events",
        None,
        json!({"stream": "channel", "channel_id": ch, "after": 0, "limit": 100}),
    ));
    let member = ok(&who.call(
        net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 100}),
    ));
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 100})));
    format!("{events:?} {stream} {member} {page}")
}

#[test]
fn a_blocked_post_or_edit_is_seen_by_nobody_now_or_later() {
    let (mut net, _files, mut f, _cards) = setup(2, 1);
    let ch = f.general;
    let mut author = f.members.remove(0);
    let mut other = f.members.remove(0);
    let (_, _) = post(&mut net, &mut author, ch, SECRET);
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("no".into()));
    // An edit refused the same way.
    let (rid, _) = post(&mut net, &mut author, ch, "harmless");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Allow);
    author.pull(&mut net);
    let msg = ok(&author.take_response(rid).unwrap())["message_id"].clone();
    let edit = json!({"message_id": msg, "content": SECRET});
    send(
        &mut net,
        &mut author,
        "message.edit",
        RequestId::random().unwrap(),
        ch,
        &edit,
    );
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("no".into()));

    let mut late = net.connect("late");
    let link = invite(&mut net, &mut f.owner);
    ok(&late.redeem(&mut net, f.genesis.community_id, &link, "late"));
    for who in [&mut f.owner, &mut other, &mut author, &mut late] {
        let seen = everything(&mut net, who, ch);
        assert!(!seen.contains(SECRET), "{seen}");
        assert!(
            seen.contains("harmless"),
            "the allowed post is there: {seen}"
        );
    }
    assert_eq!(history(&mut net, &mut other, ch), ["harmless"]);
    // Not in the database either.
    let raw = std::fs::read(&net.path).unwrap();
    let wal = std::fs::read(net.path.with_extension("db-wal")).unwrap_or_default();
    let needle = SECRET.as_bytes();
    for bytes in [raw, wal] {
        assert!(!bytes.windows(needle.len()).any(|w| w == needle));
    }
}
