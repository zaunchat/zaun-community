//! Binding responses: `invite.redeem` and `membership.request` bind only to the community
//! that was requested (§6.1, §8.6, §8.9).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::member::{self, RegistrationTarget};
use zaun_community_protocol::client::owner::Genesis;
use zaun_community_protocol::client::{ClientEvent, ProtocolError, Session};
use zaun_community_protocol::command::invite::Admitted;
use zaun_community_protocol::command::object::Cursors;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{CommunityId, RequestId};
use zaun_community_protocol::model::MembershipState;

/// A verified, unbound session that targets the genesis community.
fn targeting(host: &mut FakeHost) -> (Session, Genesis) {
    let g = make_genesis();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    (s, g)
}

fn admitted(g: &Genesis, community: CommunityId) -> Admitted {
    Admitted {
        community_id: community,
        member_id: member_id(),
        state: MembershipState::Pending,
        descriptor: Some(g.descriptor.to_json()),
        delegation: Some(g.delegation.to_json()),
        cursors: Cursors {
            member: 2,
            channels: vec![],
        },
    }
}

fn request(s: &mut Session, g: &Genesis) -> RequestId {
    let target = RegistrationTarget {
        community_id: g.community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_challenge: s.host_challenge().unwrap(),
    };
    let body = member::request_body(target, &key(MEMBER), "Ana", None, NOW).unwrap();
    // §7.1, §8.9: `membership.request` names its target in the envelope's `community_id`.
    s.send(&body, Some(g.community_id()), None, NOW).unwrap()
}

#[test]
fn membership_request_binds_to_the_verified_community() {
    let mut host = FakeHost::new();
    let (mut s, g) = targeting(&mut host);
    let id = request(&mut s, &g);
    let env = host.take(&mut s).remove(0);
    assert_eq!(env.community_id, Some(g.community_id()));
    feed(&mut s, host.ok(id, &admitted(&g, g.community_id())), NOW);
    let binding = s.binding().unwrap();
    assert_eq!(
        (binding.community_id, binding.member_id),
        (g.community_id(), member_id())
    );
    assert_eq!(s.cursors().member(), 2);
}

#[test]
fn a_response_for_another_community_does_not_bind() {
    let mut host = FakeHost::new();
    let (mut s, g) = targeting(&mut host);
    let id = request(&mut s, &g);
    host.take(&mut s);
    let other = CommunityId::from_bytes([5; 32]);
    let e = feed(&mut s, host.ok(id, &admitted(&g, other)), NOW);
    assert!(e.iter().any(|e| matches!(
        e,
        ClientEvent::ProtocolError(ProtocolError::BindingMismatch)
    )));
    assert!(s.binding().is_none());
    assert_eq!(s.cursors().member(), 0);
}

#[test]
fn a_reauthentication_binds_without_moving_the_cursors() {
    use zaun_community_protocol::client::member::{ReauthTarget, reauth_body};
    let mut host = FakeHost::new();
    let (mut s, g) = targeting(&mut host);
    let target = ReauthTarget {
        community_id: g.community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        delegation_epoch: 1,
        host_challenge: s.host_challenge().unwrap(),
    };
    let body = reauth_body(&key(MEMBER), target, NOW).unwrap();
    let id = s.send(&body, Some(g.community_id()), None, NOW).unwrap();
    host.take(&mut s);
    // The host's copy of the member stream is at 2; the client resumes from its own cursor.
    feed(&mut s, host.ok(id, &admitted(&g, g.community_id())), NOW);
    let binding = s.binding().unwrap();
    assert_eq!(
        (binding.community_id, binding.member_id),
        (g.community_id(), member_id())
    );
    assert_eq!(s.cursors().member(), 0);
}
