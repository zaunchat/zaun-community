//! Prepared commands: made and stored before sending, then sent, or sent again after a
//! restart, with the same `request_id` and bytes (§7.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::client_host as fixture;

use fixture::*;
use zaun_community_protocol::client::{ClientError, ClientEvent, Prepared};
use zaun_community_protocol::command::{message, signal};
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::limits::DAY_MS;

fn post(c: CommunityId) -> Prepared {
    let body = message::Send {
        components: Vec::new(),
        flags: None,
        content: "kept through a restart".into(),
        reply_to: None,
        mentions: None,
        attachments: vec![],
        embeds: Vec::new(),
        sticker_ids: Vec::new(),
        sealed: None,
    };
    Prepared::new(&body, Some(c), Some(ChannelId::from_bytes([3; 16]))).unwrap()
}

#[test]
fn a_stored_command_goes_out_byte_identical_from_a_new_session() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let c = g.community_id();
    let made = post(c);
    let mut first = bound_session(&mut host, &g);
    first.send_prepared(&made, NOW, NOW).unwrap();
    let sent = commands(&mut first);
    // The app is killed; the outbox kept the text and reads it back after the restart.
    let stored = Prepared::parse(&made.text).unwrap();
    assert_eq!(
        (stored.request_id, stored.kind),
        (made.request_id, "message.send")
    );
    let mut again = bound_session(&mut host, &g);
    assert_eq!(
        again.send_prepared(&stored, NOW, NOW + 5).unwrap(),
        made.request_id
    );
    assert_eq!(commands(&mut again), sent);
    // Sending it again while it is pending adds nothing: the session resends it itself.
    again.send_prepared(&stored, NOW, NOW + 6).unwrap();
    assert!(commands(&mut again).is_empty());
    assert!(again.is_pending(&made.request_id));
}

#[test]
fn a_stored_command_is_abandoned_a_day_after_it_was_made() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let made = post(g.community_id());
    let mut s = bound_quiet_session(&mut host, &g);
    let t = NOW + DAY_MS;
    s.send_prepared(&made, NOW + 1_000, t).unwrap();
    let events = s.poll_timeouts(t + 1_000);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ClientEvent::GaveUp { request_id, .. } if *request_id == made.request_id)),
        "{events:?}"
    );
}

#[test]
fn a_prepared_command_waits_for_the_welcome_and_names_its_community() {
    let g = make_genesis();
    let made = post(g.community_id());
    let mut s = session(Some(g.community_id()));
    assert_eq!(
        s.send_prepared(&made, NOW, NOW).unwrap_err(),
        ClientError::NotReady
    );
    let other = post(CommunityId::from_bytes([0x77; 32]));
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    assert_eq!(
        s.send_prepared(&other, NOW, NOW).unwrap_err(),
        ClientError::WrongCommunity
    );
}

#[test]
fn a_renewed_command_keeps_its_body_under_a_new_id_and_signals_are_never_prepared() {
    let made = post(CommunityId::from_bytes([1; 32]));
    let renewed = made.renewed().unwrap();
    assert_ne!(renewed.request_id, made.request_id);
    let body = |p: &Prepared| {
        let v: serde_json::Value = serde_json::from_str(&p.text).unwrap();
        v["body"].clone()
    };
    assert_eq!(body(&renewed), body(&made));
    assert_eq!(renewed.kind, made.kind);
    let typing = signal::Typing::default();
    assert!(matches!(
        Prepared::new(&typing, None, None),
        Err(ClientError::WrongKind(_))
    ));
}
