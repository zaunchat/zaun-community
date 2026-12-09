//! History a member may read after policy changes and across sessions (specification §8.5,
//! §10.6): the stricter of the stamped and the current policy wins, `none` starts at the
//! head every session, and every path that reads a message applies the same rule.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, invite, ok};
use zaun_community_protocol::ids::{ChannelId, MessageId};

fn post(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn set_history(net: &mut Net, owner: &mut Client, ch: ChannelId, t: &str) {
    ok(&owner.call(
        net,
        "channel.update",
        Some(ch),
        json!({ "history": { "t": t } }),
    ));
}

fn texts(page: &Value) -> Vec<String> {
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap().to_owned())
        .collect()
}

fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<String> {
    texts(&ok(&who.call(
        net,
        "message.history",
        Some(ch),
        json!({ "limit": 50 }),
    )))
}

/// Every message text in the channel stream `sync.events` serves from the start.
fn synced(net: &mut Net, who: &mut Client, ch: ChannelId) -> String {
    let page = ok(&who.call(
        net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": ch, "after": 0, "limit": 100 }),
    ));
    page["events"].to_string()
}

#[test]
fn a_policy_change_never_exposes_older_since_joined_history() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stricter", 1);
    let ch = f.general;
    let c = f.genesis.community_id;
    set_history(&mut net, &mut f.owner, ch, "since_joined");
    net.clock.advance(1_000);
    let old = post(&mut net, &mut f.owner, ch, "before you");
    net.clock.advance(1_000);
    set_history(&mut net, &mut f.owner, ch, "full");
    post(&mut net, &mut f.owner, ch, "after the change");
    net.clock.advance(1_000);
    let link = invite(&mut net, &mut f.owner);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    post(&mut net, &mut f.owner, ch, "welcome");
    // The member who was there reads it all.
    assert_eq!(
        history(&mut net, &mut f.members[0], ch),
        ["before you", "after the change", "welcome"]
    );
    // The late member never reads what was posted under `since_joined` before it joined.
    assert_eq!(
        history(&mut net, &mut late, ch),
        ["after the change", "welcome"]
    );
    assert!(!synced(&mut net, &mut late, ch).contains("before you"));
    // Nor through any other path that names the message.
    let react = late.call(
        &mut net,
        "reaction.add",
        Some(ch),
        json!({ "message_id": old, "emoji": "👍" }),
    );
    assert_eq!(code(&react), "NOT_FOUND");
    let report = late.call(
        &mut net,
        "report.create",
        None,
        json!({ "category": { "t": "rules" }, "target": { "t": "message", "c": old },
                "evidence_message_ids": [] }),
    );
    assert_eq!(code(&report), "NOT_FOUND");
    let reply = late.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "re", "reply_to": old }),
    );
    assert_eq!(code(&reply), "NOT_FOUND");
}

#[test]
fn none_starts_at_the_head_of_every_session() {
    let mut net = Net::new();
    let mut f = community(&mut net, "None", 1);
    let ch = f.general;
    let c = f.genesis.community_id;
    set_history(&mut net, &mut f.owner, ch, "none");
    post(&mut net, &mut f.owner, ch, "while you were here");
    assert_eq!(
        history(&mut net, &mut f.members[0], ch),
        ["while you were here"]
    );
    // A new session: only what is posted from now on (§10.6).
    f.members[0].hello(&mut net, Some(c));
    post(&mut net, &mut f.owner, ch, "this session");
    assert_eq!(history(&mut net, &mut f.members[0], ch), ["this session"]);
    let events = synced(&mut net, &mut f.members[0], ch);
    assert!(!events.contains("while you were here"), "{events}");
    // Leaving `none` keeps what was posted under it hidden: the stricter wins.
    set_history(&mut net, &mut f.owner, ch, "full");
    post(&mut net, &mut f.owner, ch, "open again");
    assert_eq!(history(&mut net, &mut f.members[0], ch), ["open again"]);
}

/// Pages `message.history` with `limit` in one direction until `has_more` is false; every
/// page that says more exist must give a cursor to continue from.
fn page_all(net: &mut Net, who: &mut Client, ch: ChannelId, limit: u32, up: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cursor: Option<u64> = None;
    for _ in 0..20 {
        let mut body = json!({ "limit": limit });
        match (up, cursor) {
            (true, c) => body["after"] = json!(c.unwrap_or(0)),
            (false, Some(c)) => body["before"] = json!(c),
            (false, None) => {}
        }
        let page = ok(&who.call(net, "message.history", Some(ch), body));
        let seqs: Vec<u64> = page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["sequence"].as_u64().unwrap())
            .collect();
        let texts = texts(&page);
        if up {
            out.extend(texts);
        } else {
            out.splice(0..0, texts);
        }
        if page["has_more"] != true {
            return out;
        }
        assert!(!seqs.is_empty(), "an empty page with has_more: {page}");
        cursor = Some(if up { *seqs.last().unwrap() } else { seqs[0] });
    }
    panic!("never ended: {out:?}");
}

#[test]
fn paging_crosses_a_hidden_era_in_both_directions() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Paging", 0);
    let ch = f.general;
    let c = f.genesis.community_id;
    for t in ["f1", "f2"] {
        post(&mut net, &mut f.owner, ch, t);
    }
    set_history(&mut net, &mut f.owner, ch, "since_joined");
    for i in 0..7 {
        post(&mut net, &mut f.owner, ch, &format!("hidden {i}"));
    }
    set_history(&mut net, &mut f.owner, ch, "full");
    post(&mut net, &mut f.owner, ch, "f3");
    net.clock.advance(1_000);
    let link = invite(&mut net, &mut f.owner);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    post(&mut net, &mut f.owner, ch, "w");
    let want = ["f1", "f2", "f3", "w"];
    assert_eq!(page_all(&mut net, &mut late, ch, 2, false), want);
    assert_eq!(page_all(&mut net, &mut late, ch, 2, true), want);
}
