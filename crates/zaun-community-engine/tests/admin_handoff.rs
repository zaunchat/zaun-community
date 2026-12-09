//! Ownership transfer and host hand-off through `community.descriptor.publish` (§4.3, §8.1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::{Value, json};
use support::*;
use zaun_community_engine::transport::Control;
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{CommunityId, RequestId};

/// `community.rotations` on an unbound (negotiated) connection naming `c`.
fn unbound_rotations(net: &mut Net, c: Option<CommunityId>) -> Value {
    let mut client = net.connect("unbound");
    client.hello(net, c);
    let rid = RequestId::random().unwrap();
    client.call_with(
        net,
        "community.rotations",
        rid,
        c,
        None,
        &json!({ "limit": 4 }),
    )
}

#[test]
fn ownership_moves_with_the_owner_binding() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Transfer", 2);
    let mut root = Root::of(&f.genesis);
    let stranger = SecretKey::generate().unwrap().public_key();
    let (_, unknown) = root.revise(net.clock_now(), |d| d.owner_member_key = stranger);
    let resp = f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        body(&unknown),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "descriptor");

    let heir = f.members[0].key.public_key();
    let (signed, b) = root.revise(net.clock_now(), |d| d.owner_member_key = heir);
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    root.accept(&signed);
    let got = ok(&f.members[1].call(&mut net, "community.get", None, json!({})));
    assert_eq!(got["owner_id"], json!(member_of(&f.members[0])));
    // The new owner needs no bit; the old one is an ordinary member now.
    ok(&f.members[0].call(
        &mut net,
        "community.update",
        None,
        json!({ "default_slowmode_s": 3 }),
    ));
    let (_, next) = root.revise(net.clock_now(), |d| d.name = "Next".into());
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&next));
    assert_eq!(code(&resp), "FORBIDDEN");
}

#[test]
fn a_delegation_to_another_host_ends_operation_here() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Handoff", 1);
    let c = f.genesis.community_id;
    let root = Root::of(&f.genesis);
    let other = owner::HostInfo::new(
        SecretKey::generate().unwrap().public_key(),
        vec!["simplex:/contact#/?v=2&smp=other".to_owned()],
    );
    let now = net.clock_now();
    let g = delegate(&root.key, c, &other, 2, None, now).unwrap();
    let (_, b) =
        publish_body(next_revision(&root.current, now), &root.key, Some(&g), None).unwrap();
    let resp = ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    assert_eq!(resp["revision"], 2);
    f.members[0].pull(&mut net);
    let seen = f.members[0].events_of("community.descriptor_updated");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["body"]["delegation"], json!(g.to_json()));

    let refused = f.members[0].call(&mut net, "community.rotations", None, json!({ "limit": 4 }));
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
    let refused = f.members[0].call(
        &mut net,
        "channel.update",
        Some(f.general),
        json!({ "name": "x" }),
    );
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
    // Every other command group is refused too (pipeline check), not only the admin groups.
    let refused = f.members[0].call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "still here?" }),
    );
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
    // The welcome no longer offers the community.
    let mut fresh = net.connect("fresh");
    let welcome = fresh.hello(&mut net, Some(c));
    assert!(welcome.get("descriptor").is_none_or(Value::is_null));
    assert_eq!(code(&unbound_rotations(&mut net, Some(c))), "NOT_FOUND");
}

/// A community of the owner and two members, handed off to another host by the owner.
fn handed_off() -> (Net, Fixture) {
    let mut net = Net::new();
    let mut f = community(&mut net, "Leaving", 2);
    let c = f.genesis.community_id;
    let root = Root::of(&f.genesis);
    let other = owner::HostInfo::new(
        SecretKey::generate().unwrap().public_key(),
        vec!["simplex:/contact#/?v=2&smp=other".to_owned()],
    );
    let now = net.clock_now();
    let g = delegate(&root.key, c, &other, 2, None, now).unwrap();
    let (_, b) =
        publish_body(next_revision(&root.current, now), &root.key, Some(&g), None).unwrap();
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    (net, f)
}

#[test]
fn a_hand_off_tells_every_member_the_publisher_included() {
    let (mut net, mut f) = handed_off();
    f.owner.pull(&mut net);
    assert_eq!(
        f.owner.events_of("community.descriptor_updated").len(),
        1,
        "the publisher gets the update"
    );
    for m in &mut f.members {
        m.pull(&mut net);
        assert_eq!(m.events_of("community.descriptor_updated").len(), 1);
    }
}

#[test]
fn after_a_hand_off_another_member_is_refused() {
    let (mut net, mut f) = handed_off();
    let refused = f.members[1].call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "anyone?" }),
    );
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
    let refused = f.owner.call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "still mine?" }),
    );
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
}

#[test]
fn after_a_hand_off_every_connection_closes_after_the_grace_period() {
    let (mut net, f) = handed_off();
    let everyone: Vec<_> = std::iter::once(&f.owner)
        .chain(&f.members)
        .map(|m| m.tref.clone())
        .collect();
    for tref in &everyone {
        assert!(
            !net.transport
                .controls
                .contains(&Control::Close(tref.clone()))
        );
    }
    net.advance(60_000);
    for tref in &everyone {
        assert!(
            net.transport
                .controls
                .contains(&Control::Close(tref.clone())),
            "{tref:?} closes after the grace period"
        );
    }
}

/// The root key never doubles as the owner's member key, at creation or by a transfer.
#[test]
fn the_root_key_cannot_be_the_owner_member_key() {
    let mut net = Net::new();
    // community.create with a genesis whose owner binding is its own root key.
    let root = SecretKey::generate().unwrap();
    let mut owner = net.connect("root-owner");
    owner.key = SecretKey::from_bytes(root.expose_secret());
    owner.hello(&mut net, None);
    let g = genesis_with_root(
        root,
        &net.host_public_key(),
        &owner.key.public_key(),
        "Rooted",
        net.clock_now(),
    );
    let reg = registration(
        &owner.key,
        zaun_community_protocol::signed::Purpose::CreateCommunity,
        g.community_id,
        owner.host_id.unwrap(),
        owner.challenge.unwrap(),
        net.clock_now(),
    );
    let resp = owner.call_with(
        &mut net,
        "community.create",
        RequestId::random().unwrap(),
        Some(g.community_id),
        None,
        &json!({
            "descriptor": g.descriptor, "delegation": g.delegation,
            "member_public_key": owner.key.public_key(), "registration": reg,
            "profile": { "display_name": "Root owner" },
        }),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "member_public_key");

    // A transfer to a member whose member key is the root key.
    let mut f = community(&mut net, "Transfer to root", 0);
    let c = f.genesis.community_id;
    let root = Root::of(&f.genesis);
    let mut holder = net.connect("root-holder");
    holder.key = SecretKey::from_bytes(root.key.expose_secret());
    let link = invite(&mut net, &mut f.owner);
    ok(&holder.redeem(&mut net, c, &link, "Root holder"));
    let mut d = next_revision(&root.current, net.clock_now());
    d.owner_member_key = root.key.public_key();
    let signed = zaun_community_protocol::signed::SignedObject::sign(d, &root.key).unwrap();
    let resp = f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        json!({ "descriptor": signed.to_json() }),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "descriptor");
}
