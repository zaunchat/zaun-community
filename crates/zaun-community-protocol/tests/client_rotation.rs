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
    // Only the committed recovery key rotates; the current root key does not.
    let refused = owner::rotate_root(current, &key(ROOT), NOW + 1);
    assert_eq!(refused.unwrap_err(), BuildError::WrongRecoveryKey);
    let rotated = owner::rotate_root(current, &key(ROOT2), NOW + 1).unwrap();
    assert_eq!(
        rotated.next_root_hash,
        crypto::next_root_hash(&rotated.recovery.public_key())
    );
    let rotation = rotated.link.clone();
    let next = owner::rotated_revision(current, &rotated, NOW + 1);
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

/// The chain a welcome verified is kept: after a second rotation, the next hello of the same
/// session still verifies, though only the latest rotation is embedded (§4.1 field 5).
#[test]
fn a_session_keeps_the_rotation_chain_it_verified() {
    let g = make_genesis();
    let first = owner::rotate_root(g.descriptor.object(), &key(ROOT2), NOW).unwrap();
    let rev2 = owner::rotated_revision(g.descriptor.object(), &first, NOW);
    let d2 = owner::resign_delegation(&key(ROOT2), g.delegation.object()).unwrap();
    let (rev2, _) = owner::publish_body(rev2, &key(ROOT2), Some(&d2), None).unwrap();
    let third = &first.recovery;
    let second = owner::rotate_root(rev2.object(), third, NOW + 1).unwrap();
    let rev3 = owner::rotated_revision(rev2.object(), &second, NOW + 1);
    let d3 = owner::resign_delegation(third, g.delegation.object()).unwrap();
    let (rev3, _) = owner::publish_body(rev3, third, Some(&d3), None).unwrap();
    let first = first.link;

    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let at_one = owner::Genesis {
        descriptor: rev2,
        delegation: d2,
    };
    let events = feed(&mut s, host.welcome(&hello, Some(&at_one), None, None), NOW);
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    assert_eq!(s.community().unwrap().chain().links(), [first]);

    s.hello(NOW + 2).unwrap();
    let hello = host.take(&mut s).remove(0);
    let at_two = owner::Genesis {
        descriptor: rev3,
        delegation: d3,
    };
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(&at_two), None, None),
        NOW + 2,
    );
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    let pair = s.community().unwrap();
    assert_eq!(pair.state().rotation_seq, 2);
    assert_eq!(pair.chain().links().len(), 2);
}
