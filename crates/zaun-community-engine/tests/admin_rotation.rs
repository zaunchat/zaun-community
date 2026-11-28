//! Root rotation and `community.rotations`, bound and unbound (specification §4.6, §8.1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod admin_common;
mod support;

use admin_common::*;
use support::*;

use serde_json::{Value, json};
use zaun_community_protocol::client::owner::{
    next_revision, publish_body, resign_delegation, rotate_root, rotated_revision,
};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{CommunityId, RequestId};

/// Rotates the root key in a new revision; returns the publish body.
fn rotate(root: &mut Root, now: u64, resign: bool) -> Value {
    let new_key = SecretKey::generate().unwrap();
    let link = rotate_root(&root.current, &root.key, &new_key, now).unwrap();
    let d = rotated_revision(&root.current, link, &new_key.public_key(), now);
    let g = resign_delegation(&new_key, root.delegation.object()).unwrap();
    let (signed, b) = publish_body(d, &new_key, resign.then_some(&g), None).unwrap();
    if resign {
        root.key = new_key;
        root.delegation = g;
        root.accept(&signed);
    }
    body(&b)
}

#[test]
fn rotations_are_stored_and_paged() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Rotate", 1);
    let mut root = Root::of(&f.genesis);
    let empty =
        ok(&f.members[0].call(&mut net, "community.rotations", None, json!({ "limit": 4 })));
    assert_eq!(empty["rotations"], json!([]));

    // Without a delegation re-signed by the new root, the stored one no longer verifies.
    let stale = rotate(&mut root, net.clock_now(), false);
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, stale);
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
    assert_eq!(resp["error"]["object"], "delegation");

    let first = rotate(&mut root, net.clock_now(), true);
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, first));
    let r1 = root.current.rotations[0].bytes.clone();
    // A plain revision under the new key repeats the latest rotation.
    let (signed, plain) = root.revise(net.clock_now(), |d| d.name = "Rotated".into());
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&plain)));
    root.accept(&signed);
    let second = rotate(&mut root, net.clock_now(), true);
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, second));
    let r2 = root.current.rotations[0].bytes.clone();

    let b64 = |b: &[u8]| json!(zaun_community_protocol::b64::encode(b));
    let all = ok(&f.members[0].call(&mut net, "community.rotations", None, json!({ "limit": 4 })));
    let list = all["rotations"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["bytes"], b64(&r1));
    assert_eq!(list[1]["bytes"], b64(&r2));
    assert!(all.get("next").is_none_or(Value::is_null));
    let page = ok(&f.members[0].call(&mut net, "community.rotations", None, json!({ "limit": 1 })));
    assert_eq!(page["rotations"].as_array().unwrap().len(), 1);
    assert_eq!(page["next"], 1);
    let rest = ok(&f.members[0].call(
        &mut net,
        "community.rotations",
        None,
        json!({ "after": 1, "limit": 4 }),
    ));
    assert_eq!(rest["rotations"][0]["bytes"], b64(&r2));

    // The genesis key can no longer sign a revision.
    let old = Root::of(&f.genesis);
    let mut d = next_revision(&root.current, net.clock_now());
    d.root_public_key = old.key.public_key();
    d.rotations.clear();
    let (_, forged) = publish_body(d, &old.key, None, None).unwrap();
    let resp = f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        body(&forged),
    );
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
}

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
fn rotations_are_served_to_an_unbound_connection() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Public", 0);
    let c = f.genesis.community_id;
    let mut root = Root::of(&f.genesis);
    let first = rotate(&mut root, net.clock_now(), true);
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, first));
    let page = ok(&unbound_rotations(&mut net, Some(c)));
    let list = page["rotations"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    let bytes = json!(zaun_community_protocol::b64::encode(
        &root.current.rotations[0].bytes
    ));
    assert_eq!(list[0]["bytes"], bytes);
    let unknown = unbound_rotations(&mut net, Some(CommunityId::from_bytes([7; 32])));
    assert_eq!(code(&unknown), "NOT_FOUND");
    let unnamed = unbound_rotations(&mut net, None);
    assert_eq!(code(&unnamed), "BAD_REQUEST");
}
