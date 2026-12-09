//! Tiered push (specification §10.5): a channel event goes in full only to connections that
//! view its channel or never said what they view, to bots, to the members it mentions and
//! to DM participants; every other recipient gets `channel.activity` digests with the
//! channel's head, and catches up exactly with `sync.events` when it views the channel.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_engine::conn::digest_ms;

fn view(net: &mut Net, who: &mut Client, channel: Value) {
    signal(
        net,
        who,
        "signal.presence",
        None,
        json!({ "viewing": channel }),
    );
}

fn post(net: &mut Net, who: &mut Client, ch: zaun_community_protocol::ids::ChannelId, body: Value) {
    ok(&who.call(net, "message.send", Some(ch), body));
}

/// Acks the member stream as far as `who` got it, and no channel.
fn ack_member_only(net: &mut Net, who: &mut Client) {
    let member = who
        .events
        .iter()
        .filter(|e| e["stream"] == "member")
        .filter_map(|e| e["sequence"].as_u64())
        .max()
        .unwrap_or(0);
    let rid = zaun_community_protocol::ids::RequestId::random().unwrap();
    let body = json!({ "member": member, "channels": [] });
    let text = who.envelope("sync.ack", rid, who.community, None, &body);
    who.send_text(net, &text);
}

fn seqs(events: &[Value]) -> Vec<u64> {
    events
        .iter()
        .map(|e| e["sequence"].as_u64().unwrap())
        .collect()
}

#[test]
fn a_non_viewer_gets_digests_not_the_events_then_catches_up_exactly_when_it_views() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Tiers", 2);
    let g = f.general;
    view(&mut net, &mut f.members[0], Value::Null);
    view(&mut net, &mut f.members[1], json!(g));
    for i in 0..3 {
        post(
            &mut net,
            &mut f.owner,
            g,
            json!({ "content": format!("post {i}") }),
        );
    }
    for m in &mut f.members {
        m.pull(&mut net);
    }
    let seen = f.members[1].events_of("message.created");
    assert_eq!(seen.len(), 3, "the viewer gets every post");
    assert!(
        f.members[0].events_of("message.created").is_empty(),
        "the non-viewer gets none"
    );
    // The first digest goes at once; the next waits out the interval.
    let digests = f.members[0].events_of("channel.activity");
    assert_eq!(digests.len(), 1);
    let first = seqs(&seen)[0];
    assert_eq!(
        digests[0]["body"]["channels"],
        json!([{ "channel_id": g, "head_seq": first }])
    );
    assert!(digests[0].get("sequence").is_none());
    net.advance(digest_ms(3));
    f.members[0].pull(&mut net);
    let digests = f.members[0].events_of("channel.activity");
    assert_eq!(digests.len(), 2);
    let head = *seqs(&seen).last().unwrap();
    assert_eq!(digests[1]["body"]["channels"][0]["head_seq"], json!(head));
    // Viewing the channel, it reads exactly what it was not sent.
    view(&mut net, &mut f.members[0], json!(g));
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": g, "after": 0, "limit": 200 }),
    ));
    let fetched: Vec<Value> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "message.created")
        .cloned()
        .collect();
    assert_eq!(seqs(&fetched), seqs(&seen));
    let body = |e: &Value| e["body"].clone();
    assert_eq!(
        fetched.iter().map(body).collect::<Vec<_>>(),
        seen.iter().map(body).collect::<Vec<_>>()
    );
    // From now on it is sent the channel in full.
    post(
        &mut net,
        &mut f.owner,
        g,
        json!({ "content": "now viewed" }),
    );
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("message.created").len(), 1);
}

#[test]
fn a_mention_reaches_a_non_viewer_in_full_and_its_ack_owes_no_hint() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mentioned", 2);
    let g = f.general;
    for m in &mut f.members {
        view(&mut net, m, Value::Null);
    }
    post(&mut net, &mut f.owner, g, json!({ "content": "unseen" }));
    let target = json!(f.members[0].member.unwrap());
    let mentions = json!({ "everyone": false, "members": [target], "roles": [] });
    post(
        &mut net,
        &mut f.owner,
        g,
        json!({ "content": "hey you", "mentions": mentions }),
    );
    for m in &mut f.members {
        m.pull(&mut net);
    }
    let got = f.members[0].events_of("message.created");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["body"]["content"], "hey you");
    assert!(f.members[1].events_of("message.created").is_empty());
    // Its cursor is behind the mention (it skipped "unseen"), so its ack cannot cover it;
    // that is no lost frame.
    net.advance(31_000);
    ack_member_only(&mut net, &mut f.members[0]);
    assert!(f.members[0].events_of("sync.resume_hint").is_empty());
}

#[test]
fn a_connection_that_never_said_what_it_views_gets_everything() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Unknown", 1);
    let g = f.general;
    post(&mut net, &mut f.owner, g, json!({ "content": "one" }));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("message.created").len(), 1);
    assert!(f.members[0].events_of("channel.activity").is_empty());
}

#[test]
fn an_ack_leaving_a_frame_older_than_30_s_uncovered_gets_a_resume_hint_at_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Lost", 1);
    let g = f.general;
    post(
        &mut net,
        &mut f.owner,
        g,
        json!({ "content": "lost on the way" }),
    );
    let m = &mut f.members[0];
    let ack = ack_member_only;
    // Within 30 s an ack that does not cover it is only early.
    net.advance(20_000);
    ack(&mut net, m);
    assert!(m.events_of("sync.resume_hint").is_empty());
    net.advance(11_000);
    ack(&mut net, m);
    assert_eq!(m.events_of("sync.resume_hint").len(), 1);
    // Once per episode: the next ack does not repeat it.
    net.advance(1_000);
    ack(&mut net, m);
    assert_eq!(m.events_of("sync.resume_hint").len(), 1);
}

#[test]
fn viewing_a_channel_with_unsent_events_sends_its_digest_at_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "ViewNow", 1);
    let g = f.general;
    view(&mut net, &mut f.members[0], Value::Null);
    post(&mut net, &mut f.owner, g, json!({ "content": "first" }));
    post(&mut net, &mut f.owner, g, json!({ "content": "second" }));
    f.members[0].pull(&mut net);
    // The first digest went at once; the second post waits for the interval.
    assert_eq!(f.members[0].events_of("channel.activity").len(), 1);
    view(&mut net, &mut f.members[0], json!(g));
    let digests = f.members[0].events_of("channel.activity");
    assert_eq!(digests.len(), 2, "sent when the view arrived");
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": g, "after": 0, "limit": 200 }),
    ));
    let head = page["events"].as_array().unwrap().last().unwrap()["sequence"].clone();
    assert_eq!(digests[1]["body"]["channels"][0]["head_seq"], head);
}
