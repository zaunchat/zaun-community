//! Root rotation and `community.rotations`, bound and unbound (specification §4.6, §8.1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use support::*;

use serde_json::{Value, json};
use zaun_community_protocol::client::owner::{
    next_revision, publish_body, resign_delegation, rotate_root, rotated_revision,
};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{CommunityId, RequestId};

/// Rotates the root key to the recovery key in a new revision; returns the publish body.
fn rotate(root: &mut Root, now: u64, resign: bool) -> Value {
    let new_key = SecretKey::from_bytes(root.recovery.expose_secret());
    let rotated = rotate_root(&root.current, &new_key, now).unwrap();
    let d = rotated_revision(&root.current, &rotated, now);
    let g = resign_delegation(&new_key, root.delegation.object()).unwrap();
    let (signed, b) = publish_body(d, &new_key, resign.then_some(&g), None).unwrap();
    if resign {
        root.key = new_key;
        root.recovery = rotated.recovery;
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

/// §4.6 recovery: a thief with the root key (and the owner's session) raises the revision
/// and hands ownership to another member. The owner, no longer the owner here, publishes a
/// rotation by the recovery key with a lower revision naming its own key again: the host
/// takes it, and the old root's descriptors are dead from then on.
#[test]
fn recovery_with_the_recovery_key_supersedes_the_old_roots_descriptors() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Recover", 2);
    let mut root = Root::of(&f.genesis);
    let thief = f.members[0].key.public_key();
    let (stolen, b) = root.revise(net.clock_now(), |d| {
        d.revision = 1_000;
        d.owner_member_key = thief.clone();
    });
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    // The owner is no longer the owner: a plain revision is refused.
    let (_, plain) = root.revise(net.clock_now(), |d| d.revision = 1_001);
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&plain));
    assert_eq!(code(&resp), "FORBIDDEN");
    // Recovery: revision 2, rotated to the recovery key, owner binding back to the owner.
    let recovery = rotate(&mut root, net.clock_now(), true);
    assert_eq!(root.current.revision, 2);
    // Another member (neither owner nor named by it) cannot relay the recovery.
    let relayed = f.members[1].call(
        &mut net,
        "community.descriptor.publish",
        None,
        recovery.clone(),
    );
    assert_eq!(code(&relayed), "FORBIDDEN");
    // Nor can a non-owner make the host verify a rotation that reveals another key.
    let mut junk = Root::of(&f.genesis);
    junk.recovery = SecretKey::generate().unwrap();
    junk.current.next_root_hash =
        zaun_community_protocol::crypto::next_root_hash(&junk.recovery.public_key());
    let forged = rotate(&mut junk, net.clock_now(), true);
    let resp = f.members[1].call(&mut net, "community.descriptor.publish", None, forged);
    assert_eq!(code(&resp), "FORBIDDEN");
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, recovery));
    // The old root is dead, whatever the revision, even through the owner's session.
    let mut old = Root::of(&f.genesis);
    old.accept(&stolen);
    let (_, late) = old.revise(net.clock_now(), |d| d.revision = 5_000);
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&late));
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
    // The owner goes on from the recovered revision.
    let (signed, next) = root.revise(net.clock_now(), |d| d.name = "Recovered".into());
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&next)));
    root.accept(&signed);
    // A revision the superseded root used stays taken: a conflict, not a storage error.
    let (_, taken) = root.revise(net.clock_now(), |d| d.revision = 1_000);
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&taken));
    assert_eq!(code(&resp), "CONFLICT");
}
