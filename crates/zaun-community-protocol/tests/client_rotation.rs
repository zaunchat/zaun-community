//! Root rotation and descriptor revisions (§4.1, §4.6, §8.1 `community.descriptor.publish`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::owner;
use zaun_community_protocol::client::{BuildError, ClientEvent};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::crypto;
use zaun_community_protocol::envelope::parse_command;
use zaun_community_protocol::signed::{HostDelegation, validate_pair};

#[test]
fn rotation_and_republish_stay_valid() {
    let g = make_genesis();
    let current = g.descriptor.object();
    let rotation = owner::rotate_root(current, &key(ROOT), &key(ROOT2), NOW + 1).unwrap();
    let next =
        owner::rotated_revision(current, rotation.clone(), &key(ROOT2).public_key(), NOW + 1);
    let delegation = owner::resign_delegation(&key(ROOT2), g.delegation.object()).unwrap();
    assert_eq!(delegation.hash(), g.delegation.hash());
    // The old root can no longer sign the rotated descriptor.
    let wrong = owner::publish_body(next.clone(), &key(ROOT), Some(&delegation), None);
    assert_eq!(wrong.unwrap_err(), BuildError::WrongRootKey);
    let (signed, body) = owner::publish_body(next, &key(ROOT2), Some(&delegation), None).unwrap();
    assert_eq!(signed.object().revision, 2);
    let accepted = validate_pair(
        &g.community_id(),
        &g.descriptor.to_json(),
        &g.delegation.to_json(),
        &[],
        None,
        NOW,
    )
    .unwrap();
    let env = format!(
        r#"{{"v":1,"type":"community.descriptor.publish","request_id":"AQEBAQEBAQEBAQEBAQEBAQ","community_id":null,"body":{}}}"#,
        serde_json::to_string(&body).unwrap()
    );
    let parsed = parse_command(&env, Some(1)).unwrap();
    let Command::CommunityDescriptorPublish(p) =
        Command::parse(&parsed.kind, parsed.body.get()).unwrap()
    else {
        panic!()
    };
    let delegation_json = p.delegation.unwrap();
    validate_pair(
        &g.community_id(),
        &p.descriptor,
        &delegation_json,
        &[rotation],
        Some(accepted.state()),
        NOW,
    )
    .unwrap();
    // A client that knows only the embedded rotation verifies the welcome too.
    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let rotated = owner::Genesis {
        descriptor: signed,
        delegation,
    };
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(&rotated), None, None),
        NOW,
    );
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    assert_eq!(s.community().unwrap().state().rotation_seq, 1);
}

#[test]
fn a_new_delegation_is_referenced_by_the_published_descriptor() {
    let g = make_genesis();
    let next = owner::next_revision(g.descriptor.object(), NOW + 5);
    let d2 = owner::delegate(&key(ROOT), g.community_id(), &host_info(), 2, None, NOW + 5).unwrap();
    let (signed, _) =
        owner::publish_body(next, &key(ROOT), Some(&d2), Some(vec![1, 2, 3])).unwrap();
    let r = signed.object().delegation.unwrap();
    assert_eq!((r.epoch, r.delegation_hash), (2, d2.hash()));
    assert_eq!(signed.object().icon, Some(crypto::content_hash(&[1, 2, 3])));
    let _: &HostDelegation = d2.object();
    validate_pair(
        &g.community_id(),
        &signed.to_json(),
        &d2.to_json(),
        &[],
        None,
        NOW + 5,
    )
    .unwrap();
}
