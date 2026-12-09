//! `reaction.add` and `reaction.remove` (specification §8.5, permissions §4.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::audit_db as db;
use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MessageId};

fn post(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn react(net: &mut Net, by: &mut Client, ch: ChannelId, m: MessageId, emoji: &str) -> Value {
    by.call(
        net,
        "reaction.add",
        Some(ch),
        json!({ "message_id": m, "emoji": emoji }),
    )
}

fn unreact(net: &mut Net, by: &mut Client, ch: ChannelId, body: Value) -> Value {
    by.call(net, "reaction.remove", Some(ch), body)
}

#[test]
fn add_and_remove_emit_channel_events_and_show_in_history() {
    let mut net = Net::new();
    let mut f = community(&mut net, "React", 2);
    let g = f.general;
    let m = post(&mut net, &mut f.owner, g, "hi");
    ok(&react(&mut net, &mut f.members[0], g, m, "👍"));
    f.members[1].pull(&mut net);
    let added = f.members[1].events_of("reaction.added");
    assert_eq!(added.len(), 1);
    assert_eq!(added[0]["stream"], "channel");
    assert_eq!(added[0]["channel_id"], json!(g));
    assert_eq!(added[0]["body"]["emoji"], "👍");
    assert_eq!(added[0]["body"]["member_id"], json!(f.members[0].member));
    assert_eq!(added[0]["body"]["message_id"], json!(m));
    let page = ok(&f.members[0].call(&mut net, "message.history", Some(g), json!({ "limit": 10 })));
    assert_eq!(
        page["messages"][0]["reactions"],
        json!([{ "emoji": "👍", "count": 1, "me": true }])
    );

    // Adding the same reaction again changes nothing and emits nothing.
    ok(&react(&mut net, &mut f.members[0], g, m, "👍"));
    f.members[1].pull(&mut net);
    assert_eq!(f.members[1].events_of("reaction.added").len(), 1);

    ok(&unreact(
        &mut net,
        &mut f.members[0],
        g,
        json!({ "message_id": m, "emoji": "👍" }),
    ));
    f.members[1].pull(&mut net);
    let removed = f.members[1].events_of("reaction.removed");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0]["body"]["member_id"], json!(f.members[0].member));
    let again = unreact(
        &mut net,
        &mut f.members[0],
        g,
        json!({ "message_id": m, "emoji": "👍" }),
    );
    assert_eq!(code(&again), "NOT_FOUND");
}

#[test]
fn a_new_emoji_needs_add_reactions_but_joining_one_does_not() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Join", 1);
    let (g, c) = (f.general, f.genesis.community_id);
    let m = post(&mut net, &mut f.owner, g, "vote");
    db::set_everyone(&net.path, c, P::VIEW_CHANNEL | P::READ_MESSAGE_HISTORY);
    let denied = react(&mut net, &mut f.members[0], g, m, "🎉");
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(
        denied["error"]["missing"],
        P::ADD_REACTIONS.bits().to_string()
    );
    ok(&react(&mut net, &mut f.owner, g, m, "🎉"));
    ok(&react(&mut net, &mut f.members[0], g, m, "🎉"));
    // Without READ_MESSAGE_HISTORY even joining is refused.
    db::set_everyone(&net.path, c, P::VIEW_CHANNEL | P::ADD_REACTIONS);
    let blind = react(&mut net, &mut f.members[0], g, m, "🎉");
    assert_eq!(code(&blind), "FORBIDDEN");
}

#[test]
fn at_most_twenty_distinct_emoji_per_message() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cap", 1);
    let g = f.general;
    let m = post(&mut net, &mut f.owner, g, "many");
    let emoji: Vec<String> = (0..21u32)
        .map(|i| char::from_u32(0x1F600 + i).unwrap().to_string())
        .collect();
    for e in &emoji[..20] {
        ok(&react(&mut net, &mut f.owner, g, m, e));
    }
    let full = react(&mut net, &mut f.members[0], g, m, &emoji[20]);
    assert_eq!(code(&full), "CONFLICT");
    assert_eq!(full["error"]["reason"], "limit_reached");
    ok(&react(&mut net, &mut f.members[0], g, m, &emoji[3]));
}

#[test]
fn emoji_validation_is_approximate_but_rejects_text() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Emoji", 0);
    let g = f.general;
    let m = post(&mut net, &mut f.owner, g, "x");
    for bad in ["", "ok", "a b", "👍 ", "\u{7}👍"] {
        assert_eq!(
            code(&react(&mut net, &mut f.owner, g, m, bad)),
            "BAD_REQUEST",
            "{bad:?}"
        );
    }
    let long = "👍".repeat(17);
    assert_eq!(
        code(&react(&mut net, &mut f.owner, g, m, &long)),
        "PAYLOAD_TOO_LARGE"
    );
    ok(&react(&mut net, &mut f.owner, g, m, "1\u{fe0f}\u{20e3}"));
    ok(&react(
        &mut net,
        &mut f.owner,
        g,
        m,
        "👨\u{200d}👩\u{200d}👧",
    ));
}
