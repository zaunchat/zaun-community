//! Owner flow: genesis pair, `community.create`, root rotation, welcome verification
//! (§4.3, §4.5, §4.6, §6.2, §8.1).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{
    BuildError, ClientEvent, ExpectedHost, Session, SessionConfig,
};
use zaun_community_protocol::command::object::Cursors;
use zaun_community_protocol::command::{Command, community};
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::HostId;
use zaun_community_protocol::signed::{
    MemberKeyRegistration, Purpose, RegistrationExpectation, Scopes, validate_pair,
};

#[test]
fn genesis_pair_is_valid_for_the_host() {
    let g = make_genesis();
    // The id commits to the recovery key ROOT2 (pre-rotation, §2).
    let committed = crypto::next_root_hash(&key(ROOT2).public_key());
    assert_eq!(
        g.community_id(),
        crypto::community_id(&key(ROOT).public_key(), &committed)
    );
    let d = g.descriptor.object();
    assert_eq!(
        (d.genesis_next_hash, d.next_root_hash),
        (committed, committed)
    );
    assert_eq!(d.revision, 1);
    assert_eq!(d.owner_member_key, key(MEMBER).public_key());
    let pair = validate_pair(
        &g.community_id(),
        &g.descriptor.to_json(),
        &g.delegation.to_json(),
        &[],
        None,
        NOW,
    )
    .unwrap();
    let delegation = pair.delegation().object();
    assert_eq!(delegation.host_id, crypto::host_id(&key(HOST).public_key()));
    assert!(delegation.grants(Scopes::V1_HOST));
    assert_eq!(delegation.epoch, 1);
}

#[test]
fn host_info_from_advertised_checks_the_id() {
    let pk = key(HOST).public_key();
    let id = crypto::host_id(&pk);
    assert!(HostInfo::from_advertised(id, pk.clone(), vec!["a".into()]).is_ok());
    let wrong = HostInfo::from_advertised(HostId::from_bytes([1; 32]), pk, vec!["a".into()]);
    assert_eq!(wrong, Err(BuildError::HostId));
}

#[test]
fn create_envelope_parses_and_validates_at_the_host() {
    let mut host = FakeHost::new();
    let config = SessionConfig::new(
        ExpectedHost::Id(crypto::host_id(&key(HOST).public_key())),
        None,
    );
    let mut s = Session::new(config);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    feed(&mut s, host.welcome(&hello, None, None, None), NOW);
    let g = make_genesis();
    let challenge = s.host_challenge().unwrap();
    assert_eq!(challenge, host.challenge);
    let body = owner::create_body(&g, &key(MEMBER), challenge, "Owner", NOW).unwrap();
    let id = s.send(&body, Some(g.community_id()), None, NOW).unwrap();
    let env = host.take(&mut s).remove(0);
    assert_eq!(env.kind, "community.create");
    assert_eq!(env.community_id, Some(g.community_id()));
    let Command::CommunityCreate(create) = Command::parse(&env.kind, env.body.get()).unwrap()
    else {
        panic!("not a create")
    };
    let expectation = RegistrationExpectation {
        purpose: Purpose::CreateCommunity,
        community_id: g.community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_challenge: host.challenge,
    };
    MemberKeyRegistration::verify_for_host(
        &create.registration,
        &create.member_public_key,
        &expectation,
        1,
    )
    .unwrap();
    validate_pair(
        &g.community_id(),
        &create.descriptor,
        &create.delegation,
        &[],
        None,
        NOW,
    )
    .unwrap();
    // The response binds the session.
    let created = community::Created {
        community_id: g.community_id(),
        member_id: member_id(),
        cursors: Cursors::default(),
    };
    let events = feed(&mut s, host.ok(id, &created), NOW);
    assert!(matches!(&events[..], [ClientEvent::Response(r)] if r.result.is_ok()));
    assert_eq!(s.binding().unwrap().member_id, member_id());
}

#[test]
fn create_body_rejects_a_non_owner_key() {
    let g = make_genesis();
    let challenge = FakeHost::new().challenge;
    let err = owner::create_body(&g, &key(OTHER), challenge, "Owner", NOW).unwrap_err();
    assert_eq!(err, BuildError::OwnerKey);
}

/// The root key never doubles as the owner's member key: a member key is used on every
/// connection, the root key should stay offline (§3.5, one key per role).
#[test]
fn the_root_key_cannot_be_the_owner_member_key() {
    let content = owner::DescriptorContent::new("Zaun Test");
    let err = owner::genesis(
        &key(ROOT),
        &key(ROOT2).public_key(),
        &key(ROOT).public_key(),
        content.clone(),
        &host_info(),
        NOW,
    )
    .unwrap_err();
    assert_eq!(err, BuildError::OwnerIsRoot);
    // The recovery key is a third key: neither the root key nor the owner's member key.
    for recovery in [ROOT, MEMBER] {
        let err = owner::genesis(
            &key(ROOT),
            &key(recovery).public_key(),
            &key(MEMBER).public_key(),
            content.clone(),
            &host_info(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(err, BuildError::WrongRecoveryKey);
    }
    let g = make_genesis();
    let mut next = owner::next_revision(g.descriptor.object(), NOW + 1);
    next.owner_member_key = key(ROOT).public_key();
    let err = owner::publish_body(next, &key(ROOT), None, None).unwrap_err();
    assert_eq!(err, BuildError::OwnerIsRoot);
}
