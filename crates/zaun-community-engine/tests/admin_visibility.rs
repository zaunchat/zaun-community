//! Visibility changes and floors (specification §9.3, §10.6, ADR-0014).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;
use zaun_community_protocol::bits::Permissions as P;

#[test]
fn visibility_events_reach_exactly_the_affected_members() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Vis", 2);
    let ch = f.general;
    let (m0, m1) = (member_of(&f.members[0]), member_of(&f.members[1]));
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "before" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(about(&f.members[0], "message.created", ch).len(), 1);

    let resp = ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        set(json!([member(m0, P::empty(), P::VIEW_CHANNEL)])),
    ));
    assert_eq!(resp["overrides"].as_array().unwrap().len(), 1);
    f.owner.pull(&mut net);
    for c in &mut f.members {
        c.pull(&mut net);
    }
    let lost = about(&f.members[0], "channel.deleted", ch);
    assert_eq!(lost.len(), 1);
    assert_eq!(lost[0]["body"]["reason"], "access_lost");
    assert!(about(&f.members[0], "channel.updated", ch).is_empty());
    assert!(about(&f.members[1], "channel.deleted", ch).is_empty());
    assert_eq!(about(&f.members[1], "channel.updated", ch).len(), 1);
    assert_eq!(about(&f.owner, "channel.updated", ch).len(), 1);

    // Content of the hidden channel is no longer pushed to the member who lost it.
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "after" }),
    ));
    f.members[0].pull(&mut net);
    f.members[1].pull(&mut net);
    assert_eq!(about(&f.members[0], "message.created", ch).len(), 1);
    assert_eq!(about(&f.members[1], "message.created", ch).len(), 2);
    let refused = f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "x" }),
    );
    assert_eq!(code(&refused), "NOT_FOUND");

    // Removing the override gives access back, with a floor (full history: everything).
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        json!({ "set": [], "remove": [{ "t": "member", "c": m0 }] }),
    ));
    f.members[0].pull(&mut net);
    f.members[1].pull(&mut net);
    let gained = about(&f.members[0], "channel.created", ch);
    assert_eq!(gained.len(), 1);
    assert_eq!(gained[0]["body"]["reason"], "access_gained");
    assert!(about(&f.members[1], "channel.created", ch).is_empty());
    let history = ok(&f.members[0].call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    assert_eq!(history["floor"], 0);
    assert!(about(&f.members[1], "channel.deleted", ch).is_empty());
    assert_ne!(m0, m1);
}

#[test]
fn a_regained_since_joined_channel_starts_at_the_head() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Floor", 1);
    let ch = f.general;
    let m0 = member_of(&f.members[0]);
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "history": { "t": "since_joined" } }),
    ));
    let hide = set(json!([member(m0, P::empty(), P::VIEW_CHANNEL)]));
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), hide));
    for text in ["a", "b", "c"] {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({ "content": text }),
        ));
    }
    let show = json!({ "set": [], "remove": [{ "t": "member", "c": m0 }] });
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), show));
    let history = ok(&f.members[0].call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    assert_eq!(history["messages"], json!([]));
    assert_eq!(history["floor"], 3);
}

#[test]
fn switching_to_since_joined_hides_only_what_preceded_access() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Joined", 0);
    let ch = f.general;
    let link = invite(&mut net, &mut f.owner);
    net.clock.advance(1_000);
    for text in ["a", "b"] {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({ "content": text }),
        ));
    }
    net.clock.advance(1_000);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, f.genesis.community_id, &link, "late"));
    net.clock.advance(1_000);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "c" }),
    ));
    let page = |c: &mut Client, net: &mut Net| {
        ok(&c.call(net, "message.history", Some(ch), json!({ "limit": 10 })))
    };
    let full = page(&mut late, &mut net);
    assert_eq!(full["messages"].as_array().unwrap().len(), 3);
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "history": { "t": "since_joined" } }),
    ));
    let joined = page(&mut late, &mut net);
    assert_eq!(joined["floor"], 2);
    let texts: Vec<_> = joined["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].clone())
        .collect();
    assert_eq!(texts, vec![json!("c")]);
    // The owner had access before any message: it keeps the whole history.
    let owner = page(&mut f.owner, &mut net);
    assert_eq!(owner["messages"].as_array().unwrap().len(), 3);
}
