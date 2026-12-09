//! `community.descriptor.publish`: owner only, newer revisions, signatures (§8.1, §4.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;
use zaun_community_protocol::bits::Permissions;

#[test]
fn owner_only_commands_refuse_other_members_before_anything_else() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OwnerOnly", 1);
    // Refused for who sends it, before the body is even read (permissions §6).
    // `community.descriptor.publish` is not here: a recovery (§4.6) may come from a member
    // who is not the owner yet, so its handler decides (see `publish_is_owner_only…`).
    // `bot.install` and the other management commands need `MANAGE_BOTS` now (bots_managers).
    let resp = f.members[0].call(&mut net, "bot.logs", None, json!({ "nonsense": true }));
    assert_eq!(code(&resp), "FORBIDDEN", "{resp}");
}

#[test]
fn publish_is_owner_only_and_needs_a_newer_revision() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Publish", 2);
    let c = f.genesis.community_id;
    let mut root = Root::of(&f.genesis);
    let (signed, b) = root.revise(net.clock_now(), |d| d.name = "Renamed".into());

    // A member, even one holding MANAGE_COMMUNITY, cannot publish.
    seed_role(
        &net,
        c,
        Some(member_of(&f.members[0])),
        Permissions::MANAGE_COMMUNITY,
        1,
    );
    let denied = f.members[0].call(&mut net, "community.descriptor.publish", None, body(&b));
    assert_eq!(code(&denied), "FORBIDDEN");

    let resp = ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    assert_eq!(resp["revision"], 2);
    root.accept(&signed);
    let got = ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    assert_eq!(got["descriptor"], json!(b.descriptor));
    f.members[1].pull(&mut net);
    let updated = f.members[1].events_of("community.descriptor_updated");
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0]["body"]["descriptor"], json!(b.descriptor));
    assert!(audit_actions(&net, c).contains(&"community.descriptor_publish".to_owned()));

    // The same revision again, or another one with the same number, is stale.
    let again = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b));
    assert_eq!(code(&again), "CONFLICT");
    assert_eq!(again["error"]["reason"], "stale_revision");
    let (_, same_rev) = Root {
        current: f_descriptor_rev1(&f),
        ..Root::of(&f.genesis)
    }
    .revise(net.clock_now(), |d| d.name = "Other".into());
    let stale = f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        body(&same_rev),
    );
    assert_eq!(code(&stale), "CONFLICT");
    assert_eq!(stale["error"]["reason"], "stale_revision");
}

/// The genesis descriptor (revision 1) of a fixture.
fn f_descriptor_rev1(f: &Fixture) -> zaun_community_protocol::signed::CommunityDescriptor {
    Root::of(&f.genesis).current
}

#[test]
fn a_bad_signature_is_invalid_signature() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Forged", 0);
    let root = Root::of(&f.genesis);
    let (_, mut b) = root.revise(net.clock_now(), |d| d.name = "Forged".into());
    let last = b.descriptor.sig.len() - 1;
    b.descriptor.sig[last] ^= 0x01;
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b));
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
    assert_eq!(resp["error"]["object"], "descriptor");

    // Signed by a key that is not the community's root.
    let other = Root {
        key: zaun_community_protocol::crypto::SecretKey::generate().unwrap(),
        ..Root::of(&f.genesis)
    };
    let mut d = other.current.clone();
    d.revision = 2;
    d.root_public_key = other.key.public_key();
    let (_, foreign) =
        zaun_community_protocol::client::owner::publish_body(d, &other.key, None, None).unwrap();
    let resp = f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        body(&foreign),
    );
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
}

/// A stored descriptor that no longer decodes is a corrupt row: commands that need its
/// `min_suite` answer `INTERNAL`, never fall back to suite 1 (§3.3).
#[test]
fn a_stored_descriptor_that_does_not_decode_is_internal() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Corrupt", 0);
    let c = f.genesis.community_id;
    let link = invite(&mut net, &mut f.owner);
    raw(&net)
        .execute(
            "UPDATE communities SET descriptor = x'01' WHERE community_id = ?1",
            [c.as_bytes()],
        )
        .unwrap();
    let mut joiner = net.connect("joiner");
    let resp = joiner.redeem(&mut net, c, &link, "Joiner");
    assert_eq!(code(&resp), "INTERNAL");
}
