//! Secrets never reach `Debug` or error text: root and member keys, invitation secrets in
//! links, pending `invite.redeem` bodies, and `invite.create` responses.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::member::{self, InvitePayload};
use zaun_community_protocol::client::{ClientEvent, owner};
use zaun_community_protocol::command::invite;
use zaun_community_protocol::command::object::InviteLink;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{InviteId, InviteSecret};

const SECRET: [u8; 32] = [0x5e; 32];

fn invite() -> InvitePayload {
    InvitePayload {
        community_id: make_genesis().community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_address: "simplex:/contact#x".into(),
        invite_secret: InviteSecret::from_bytes(SECRET),
        expires_at: None,
        protocol_min: 1,
        protocol_max: 1,
    }
}

fn assert_hidden(text: &str) {
    let b64 = InviteSecret::from_bytes(SECRET).expose_b64();
    assert!(!text.contains(&b64), "secret leaked: {text}");
    let link = invite().to_link().unwrap();
    assert!(!text.contains(link.expose()), "link leaked: {text}");
    assert!(!text.contains("zaun://join/"), "link leaked: {text}");
}

#[test]
fn keys_and_payloads_are_redacted() {
    let root = owner::generate_root_key().unwrap();
    let member = member::generate_member_key().unwrap();
    assert_eq!(format!("{root:?}"), "SecretKey(<redacted>)");
    assert_eq!(format!("{member:?}"), "SecretKey(<redacted>)");
    let payload = invite();
    assert_hidden(&format!("{payload:?}"));
    assert_hidden(&format!("{:?}", payload.to_link().unwrap()));
    let err =
        InvitePayload::parse(&format!("{}!", payload.to_link().unwrap().expose())).unwrap_err();
    assert_hidden(&format!("{err:?} {err}"));
    let body = member::redeem_body(
        &payload,
        &key(MEMBER),
        FakeHost::new().challenge,
        "Ana",
        NOW,
    )
    .unwrap();
    assert_hidden(&format!("{body:?}"));
}

#[test]
fn session_and_events_hide_secrets() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let body = member::redeem_body(
        &invite(),
        &key(MEMBER),
        s.host_challenge().unwrap(),
        "Ana",
        NOW,
    )
    .unwrap();
    s.send(&body, Some(g.community_id()), None, NOW).unwrap();
    // Pending (unsent and sent) envelope text is not shown.
    assert_hidden(&format!("{s:?}"));
    s.drain_transmit();
    assert_hidden(&format!("{s:?}"));
    // An invite.create response carries the link; its event's Debug hides the body.
    let id = s
        .send(
            &invite::Revoke {
                invite_id: InviteId::from_bytes([1; 16]),
            },
            Some(g.community_id()),
            None,
            NOW,
        )
        .unwrap();
    let created = invite::Created {
        invite_id: InviteId::from_bytes([1; 16]),
        link: InviteLink::new(invite().to_link().unwrap().expose().to_owned()),
        expires_at: None,
        max_uses: 0,
    };
    let events = feed(&mut s, host.ok(id, &created), NOW);
    assert!(matches!(events[..], [ClientEvent::Response(_)]));
    assert_hidden(&format!("{events:?}"));
}
