//! `activity.counts` (specification §10.5 "Tiered push"): a member that views another channel
//! gets one `channel.activity` for all its channels with new activity, each with the posts
//! and mentions it was not sent since the previous one; a client that did not offer it gets
//! heads only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, community, ok};
use zaun_community_engine::conn::digest_ms;
use zaun_community_protocol::ids::ChannelId;

fn text_channel(net: &mut Net, f: &mut Fixture, name: &str) -> ChannelId {
    let made = ok(&f.owner.call(
        net,
        "channel.create",
        None,
        json!({ "name": name, "kind": { "t": "text" } }),
    ));
    serde_json::from_value(made["channel_id"].clone()).unwrap()
}

/// A community with two text channels besides `quiet`, whose one member said hello again
/// offering `caps` and views `quiet`.
fn away(net: &mut Net, caps: &[&str]) -> (Fixture, [ChannelId; 2], ChannelId) {
    let mut f = community(net, "Counts", 1);
    let busy = [f.general, text_channel(net, &mut f, "random")];
    let quiet = text_channel(net, &mut f, "quiet");
    let c = Some(f.genesis.community_id);
    f.members[0].hello_with(net, c, caps);
    signal(
        net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "viewing": quiet }),
    );
    net.advance(4_000);
    f.members[0].pull(net);
    f.members[0].events.clear();
    (f, busy, quiet)
}

fn post(net: &mut Net, who: &mut Client, ch: ChannelId, body: Value) {
    ok(&who.call(net, "message.send", Some(ch), body));
}

#[test]
fn one_notice_covers_every_channel_with_its_posts_and_mentions() {
    let mut net = Net::new();
    let (mut f, [general, random], _) = away(&mut net, &["frag", "activity.counts"]);
    let me = json!(f.members[0].member.unwrap());
    // The first post goes in a notice at once (a quiet interval before it).
    post(&mut net, &mut f.owner, general, json!({ "content": "one" }));
    f.members[0].pull(&mut net);
    let first = f.members[0].events_of("channel.activity");
    assert_eq!(first.len(), 1);
    assert_eq!(
        first[0]["body"]["channels"][0],
        json!({ "channel_id": general, "head_seq": first[0]["body"]["channels"][0]["head_seq"],
                "messages": 1, "mentions": 0 })
    );
    // Then, within one interval: posts in two channels, a mention, an edit and a reaction.
    let mut last = Value::Null;
    for i in 0..4 {
        let sent = ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(general),
            json!({ "content": format!("g{i}") }),
        ));
        last = sent["message_id"].clone();
    }
    post(&mut net, &mut f.owner, random, json!({ "content": "r" }));
    let mentions = json!({ "everyone": false, "members": [me], "roles": [] });
    post(
        &mut net,
        &mut f.owner,
        random,
        json!({ "content": "hey you", "mentions": mentions }),
    );
    ok(&f.owner.call(
        &mut net,
        "message.edit",
        Some(general),
        json!({ "message_id": last, "content": "g3, edited" }),
    ));
    ok(&f.owner.call(
        &mut net,
        "reaction.add",
        Some(general),
        json!({ "message_id": last, "emoji": "👍" }),
    ));
    f.members[0].pull(&mut net);
    // The mention came in full at once, as before.
    let pushed = f.members[0].events_of("message.created");
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0]["body"]["content"], "hey you");
    net.advance(digest_ms(2));
    f.members[0].pull(&mut net);
    let notices = f.members[0].events_of("channel.activity");
    assert_eq!(notices.len(), 2, "one notice for both channels");
    let channels = notices[1]["body"]["channels"].as_array().unwrap().clone();
    assert_eq!(channels.len(), 2);
    let of = |ch: ChannelId| {
        channels
            .iter()
            .find(|e| e["channel_id"] == json!(ch))
            .unwrap()
            .clone()
    };
    // Four posts in general (the edit and the reaction move its head, but are no posts).
    assert_eq!(of(general)["messages"], 4);
    assert_eq!(of(general)["mentions"], 0);
    assert_eq!(of(random)["messages"], 2);
    assert_eq!(of(random)["mentions"], 1);
}

#[test]
fn a_member_s_own_posts_elsewhere_are_not_counted() {
    let mut net = Net::new();
    let (mut f, [general, _], _) = away(&mut net, &["frag", "activity.counts"]);
    // The member posts in general without viewing it: its own post is no news to it.
    post(
        &mut net,
        &mut f.members[0],
        general,
        json!({ "content": "mine" }),
    );
    net.advance(digest_ms(2));
    f.members[0].pull(&mut net);
    for n in f.members[0].events_of("channel.activity") {
        for e in n["body"]["channels"].as_array().unwrap() {
            assert_eq!(e["messages"], 0, "{n}");
        }
    }
}

#[test]
fn a_client_that_did_not_offer_it_gets_heads_only() {
    let mut net = Net::new();
    let (mut f, [general, _], _) = away(&mut net, &["frag"]);
    post(&mut net, &mut f.owner, general, json!({ "content": "one" }));
    f.members[0].pull(&mut net);
    let notices = f.members[0].events_of("channel.activity");
    assert_eq!(notices.len(), 1);
    let entry = &notices[0]["body"]["channels"][0];
    assert!(entry.get("messages").is_none() && entry.get("mentions").is_none());
    assert_eq!(entry["channel_id"], json!(general));
}
