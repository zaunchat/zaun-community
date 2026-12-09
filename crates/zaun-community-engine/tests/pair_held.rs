//! The descriptor/delegation pair goes to a session once (§6.2): the welcome gives it, or
//! confirms the one the hello names, and later responses leave it out while it is current.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::{Value, json};
use support::*;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{CommunityId, DescriptorHash, Nonce, RequestId};
use zaun_community_protocol::json::SignedJson;

/// A hello naming `held`; returns the welcome body.
fn hello_holding(
    net: &mut Net,
    client: &mut Client,
    c: CommunityId,
    held: Option<DescriptorHash>,
) -> Value {
    let body = json!({
        "versions": { "min": 1, "max": 1 },
        "client_nonce": Nonce::random().unwrap(),
        "capabilities": ["frag"],
        "community_id": null,
        "held_descriptor": held,
    });
    ok(&client.call_with(
        net,
        "session.hello",
        RequestId::random().unwrap(),
        Some(c),
        None,
        &body,
    ))
}

fn hash_of(descriptor: &Value) -> DescriptorHash {
    let signed: SignedJson = serde_json::from_value(descriptor.clone()).unwrap();
    DescriptorHash::from_bytes(content_hash(&signed.bytes))
}

fn community_item(net: &mut Net, client: &mut Client) -> Value {
    let page = ok(&client.call(net, "sync.snapshot", None, json!({ "part": "community" })));
    page["items"][0].clone()
}

#[test]
fn a_join_gets_the_pair_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Once", 0);
    let c = f.genesis.community_id;
    let secret = invite(&mut net, &mut f.owner);
    let mut m = net.connect("joiner");
    let joined = ok(&m.redeem(&mut net, c, &secret, "joiner"));
    assert!(joined.get("descriptor").is_none(), "{joined}");
    assert!(joined.get("delegation").is_none(), "{joined}");
    assert_eq!(joined["state"]["t"], "active");

    let item = community_item(&mut net, &mut m);
    assert!(item.get("descriptor").is_none(), "{item}");
    assert!(item.get("delegation").is_none(), "{item}");
    assert!(item["member"].is_object());

    // Asked for explicitly, it comes.
    let got = ok(&m.call(&mut net, "community.get", None, json!({})));
    assert!(got["descriptor"].is_object());
    assert!(got["delegation"].is_object());
}

#[test]
fn a_reconnect_naming_the_current_pair_gets_a_welcome_without_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Back", 1);
    let c = f.genesis.community_id;
    let m = &mut f.members[0];
    let full = hello_holding(&mut net, m, c, None);
    assert!(full["descriptor"].is_object());
    let held = hash_of(&full["descriptor"]);

    let short = hello_holding(&mut net, m, c, Some(held));
    assert!(short["descriptor"].is_null(), "{short}");
    assert!(short["delegation"].is_null(), "{short}");
    assert!(short["binding"].is_object());
    assert!(short["proof"].is_object());
    // Still left out later in that session.
    assert!(community_item(&mut net, m).get("descriptor").is_none());

    // Another hash: the whole pair, and later responses carry it too.
    let other = DescriptorHash::from_bytes([7; 32]);
    let again = hello_holding(&mut net, m, c, Some(other));
    assert_eq!(again["descriptor"], full["descriptor"]);
    assert!(again["delegation"].is_object());
    assert!(community_item(&mut net, m).get("descriptor").is_none());
}

#[test]
fn a_pair_published_after_the_welcome_is_sent_in_full() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Moved on", 1);
    let c = f.genesis.community_id;
    let welcome = hello_holding(&mut net, &mut f.members[0], c, None);
    let old = hash_of(&welcome["descriptor"]);

    let root = Root::of(&f.genesis);
    let (_, b) = root.revise(net.clock_now(), |d| d.name = "Renamed".into());
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));

    let item = community_item(&mut net, &mut f.members[0]);
    assert_eq!(item["descriptor"], json!(b.descriptor));
    assert!(item["delegation"].is_object());

    // A hello naming the old one gets the new one.
    let next = hello_holding(&mut net, &mut f.members[0], c, Some(old));
    assert_eq!(next["descriptor"], json!(b.descriptor));
}

#[test]
fn a_creator_holds_the_pair_it_sent() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Made here", 0);
    let item = community_item(&mut net, &mut f.owner);
    assert!(item.get("descriptor").is_none(), "{item}");
    assert!(item["member"].is_object());
}
