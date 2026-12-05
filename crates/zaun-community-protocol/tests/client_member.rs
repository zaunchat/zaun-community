//! Member registrations (§4.4), invitation links (§8.6) and the join flow.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::member::{
    self, INVITE_LINK_PREFIX, InvitePayload, LinkError, RegistrationTarget,
};
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::invite::Admitted;
use zaun_community_protocol::command::object::{ChannelCursor, Cursors};
use zaun_community_protocol::crypto;
use zaun_community_protocol::envelope::VersionRange;
use zaun_community_protocol::ids::{ChannelId, InviteSecret};
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::signed::{MemberKeyRegistration, Purpose, RegistrationExpectation};

fn payload() -> InvitePayload {
    InvitePayload {
        community_id: make_genesis().community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_address: "simplex:/contact#/?v=2-7&smp=test".into(),
        invite_secret: InviteSecret::from_bytes([0x5e; 32]),
        expires_at: Some(NOW + 1_000),
        protocol_min: 1,
        protocol_max: 1,
    }
}

#[test]
fn link_round_trip_and_strictness() {
    let p = payload();
    let link = p.to_link().unwrap();
    assert!(link.expose().starts_with(INVITE_LINK_PREFIX));
    assert_eq!(InvitePayload::parse(link.expose()).unwrap(), p);
    assert!(!p.is_expired(NOW + 1_000) && p.is_expired(NOW + 1_001));
    assert!(p.supports(VersionRange::CURRENT));
    let text = link.expose();
    assert_eq!(InvitePayload::parse("https://x/"), Err(LinkError::Prefix));
    assert_eq!(
        InvitePayload::parse(&format!("{text}=")),
        Err(LinkError::Encoding)
    );
    assert_eq!(
        InvitePayload::parse(&format!("{text}AA")),
        Err(LinkError::Payload)
    );
    assert_eq!(
        InvitePayload::parse(&text[..text.len() - 8]),
        Err(LinkError::Payload)
    );
    let bad = InvitePayload {
        protocol_min: 0,
        ..payload()
    };
    assert_eq!(bad.to_link(), Err(LinkError::Field));
    let bad = InvitePayload {
        host_address: String::new(),
        ..payload()
    };
    assert_eq!(bad.to_link(), Err(LinkError::Field));
}

#[test]
fn registrations_verify_for_the_host() {
    let g = make_genesis();
    let target = RegistrationTarget {
        community_id: g.community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_challenge: FakeHost::new().challenge,
    };
    let member = member::generate_member_key().unwrap();
    let redeem =
        member::redeem_body(&payload(), &member, target.host_challenge, "Ana", NOW).unwrap();
    let request = member::request_body(target, &member, "Ana", Some("hi".into()), NOW).unwrap();
    for (purpose, json, key) in [
        (
            Purpose::JoinByInvitation,
            &redeem.registration,
            &redeem.member_public_key,
        ),
        (
            Purpose::MembershipRequest,
            &request.registration,
            &request.member_public_key,
        ),
    ] {
        let exp = RegistrationExpectation {
            purpose,
            community_id: target.community_id,
            host_id: target.host_id,
            host_challenge: target.host_challenge,
        };
        let ok = MemberKeyRegistration::verify_for_host(json, key, &exp, 1).unwrap();
        assert_eq!(ok.object().member_public_key, member.public_key());
        let wrong = RegistrationExpectation {
            purpose: Purpose::CreateCommunity,
            ..exp
        };
        assert!(MemberKeyRegistration::verify_for_host(json, key, &wrong, 1).is_err());
    }
    assert_eq!(redeem.invite_secret, payload().invite_secret);
    assert!(member::request_body(target, &member, "", None, NOW).is_err());
}

#[test]
fn join_by_link_verifies_and_binds() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let invite = InvitePayload::parse(payload().to_link().unwrap().expose()).unwrap();
    let mut s = Session::new(invite.session_config());
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    assert_eq!(hello_body(&hello).community_id, Some(g.community_id()));
    let e = feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    let [ClientEvent::Welcome(w)] = &e[..] else {
        panic!("{e:?}")
    };
    assert_eq!(
        w.community
            .as_ref()
            .unwrap()
            .descriptor()
            .object()
            .community_id,
        g.community_id()
    );
    let member = member::generate_member_key().unwrap();
    let body =
        member::redeem_body(&invite, &member, s.host_challenge().unwrap(), "Ana", NOW).unwrap();
    let id = s.send(&body, Some(invite.community_id), None, NOW).unwrap();
    let env = host.take(&mut s).remove(0);
    assert!(matches!(
        Command::parse(&env.kind, env.body.get()).unwrap(),
        Command::InviteRedeem(_)
    ));
    let channel = ChannelId::from_bytes([3; 16]);
    let admitted = Admitted {
        community_id: g.community_id(),
        member_id: member_id(),
        state: MembershipState::Active,
        descriptor: None,
        delegation: None,
        cursors: Cursors {
            member: 4,
            channels: vec![ChannelCursor {
                channel_id: channel,
                seq: 9,
            }],
        },
    };
    feed(&mut s, host.ok(id, &admitted), NOW);
    assert_eq!(s.binding().unwrap().member_id, member_id());
    assert_eq!(
        (s.cursors().member(), s.cursors().channel(&channel)),
        (4, Some(9))
    );
}

/// A host that restarted between a hello and its resend (or whose challenge expired) gives
/// the resend a new challenge. The session keeps the newest
/// verified one, so a registration signed after the last welcome is the one the host expects;
/// an answer that does not verify (another nonce) changes nothing.
#[test]
fn a_later_welcome_to_a_resent_hello_updates_the_challenge() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let invite = InvitePayload::parse(payload().to_link().unwrap().expose()).unwrap();
    let mut s = Session::new(invite.session_config());
    s.hello(NOW).unwrap();
    let first = host.take(&mut s).remove(0);
    s.poll_timeouts(NOW + 5_001);
    let resent = host.take(&mut s).remove(0);
    assert_eq!(first.request_id, resent.request_id);
    let e = feed(
        &mut s,
        host.welcome(&first, Some(&g), None, None),
        NOW + 5_500,
    );
    assert!(matches!(&e[..], [ClientEvent::Welcome(_)]), "{e:?}");
    let old = host.challenge;
    assert_eq!(s.host_challenge(), Some(old));

    host.challenge = zaun_community_protocol::ids::Challenge::from_bytes([0xd4; 32]);
    let forged = zaun_community_protocol::ids::Nonce::random().unwrap();
    let e = feed(
        &mut s,
        host.welcome(&resent, Some(&g), None, Some(forged)),
        NOW + 5_600,
    );
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(s.host_challenge(), Some(old));

    let e = feed(
        &mut s,
        host.welcome(&resent, Some(&g), None, None),
        NOW + 5_700,
    );
    assert!(
        e.is_empty(),
        "a repeated welcome is not reported again: {e:?}"
    );
    assert_eq!(s.host_challenge(), Some(host.challenge));
}
