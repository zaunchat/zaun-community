//! Scenarios 8, 9 and 10: unbound deadlines, tenant isolation and session errors.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, genesis, ok, registration};
use zaun_community_engine::conn::REPEAT_QUIET_MS;
use zaun_community_engine::transport::Control;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::RequestId;
use zaun_community_protocol::limits::UNBOUND_DEADLINE_MS;
use zaun_community_protocol::signed::Purpose;

#[test]
fn an_unbound_connection_is_closed_at_its_deadline() {
    let mut net = Net::new();
    let mut c = net.connect("lurker");
    c.hello(&mut net, None);
    assert_eq!(
        net.engine
            .next_deadline_ms()
            .map(|d| d <= support::T0 + UNBOUND_DEADLINE_MS),
        Some(true)
    );
    net.advance(UNBOUND_DEADLINE_MS - 1);
    assert!(net.transport.controls.is_empty());
    net.advance(1);
    assert_eq!(net.transport.controls, vec![Control::Close(c.tref.clone())]);
    // A bound connection has no deadline.
    let f = community(&mut net, "Kept", 0);
    net.advance(UNBOUND_DEADLINE_MS * 2);
    assert!(
        !net.transport
            .controls
            .contains(&Control::Close(f.owner.tref.clone()))
    );
}

#[test]
fn two_communities_on_one_host_stay_isolated() {
    let mut net = Net::new();
    let mut a = community(&mut net, "Alpha", 1);
    let mut b = community(&mut net, "Beta", 1);
    ok(&b.owner.call(
        &mut net,
        "message.send",
        Some(b.general),
        json!({ "content": "beta only" }),
    ));
    a.members[0].pull(&mut net);
    a.owner.pull(&mut net);
    for c in [&a.members[0], &a.owner] {
        assert!(!c.events.iter().any(|e| e.to_string().contains("beta only")));
    }
    b.members[0].pull(&mut net);
    assert_eq!(b.members[0].events_of("message.created").len(), 1);
    // Alpha's member cannot reach Beta's channel id, nor name Beta's community.
    let cross = a.members[0].call(
        &mut net,
        "message.send",
        Some(b.general),
        json!({ "content": "hi" }),
    );
    assert_eq!(code(&cross), "NOT_FOUND");
    let cross = a.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": b.general, "after": 0, "limit": 10 }),
    );
    assert_eq!(code(&cross), "NOT_FOUND");
    let wrong = a.members[0].call_with(
        &mut net,
        "community.get",
        RequestId::random().unwrap(),
        b.owner.community,
        None,
        &json!({}),
    );
    assert_eq!(code(&wrong), "WRONG_COMMUNITY");
}

#[test]
fn session_errors_before_hello_and_for_the_wrong_community() {
    let mut net = Net::new();
    let mut c = net.connect("early");
    let resp = c.call(&mut net, "community.get", None, json!({}));
    assert_eq!(code(&resp), "HELLO_REQUIRED");
    c.hello(&mut net, None);
    let resp = c.call(&mut net, "community.get", None, json!({}));
    assert_eq!(code(&resp), "NOT_BOUND");
    let mut f = community(&mut net, "Gamma", 1);
    let other = Some(zaun_community_protocol::ids::CommunityId::from_bytes(
        [9; 32],
    ));
    let resp = f.members[0].call_with(
        &mut net,
        "community.get",
        RequestId::random().unwrap(),
        other,
        None,
        &json!({}),
    );
    assert_eq!(code(&resp), "WRONG_COMMUNITY");
    let leave = f.owner.call(&mut net, "community.leave", None, json!({}));
    assert_eq!(code(&leave), "CONFLICT");
    assert_eq!(leave["error"]["reason"], "owner_cannot_leave");
    // A bound connection cannot redeem again.
    let again = f.members[0].call(&mut net, "invite.redeem", None, json!({}));
    assert_eq!(code(&again), "CONFLICT");
    // Non-protocol text on an unbound connection gets exactly one notice.
    let mut d = net.connect("human");
    for _ in 0..2 {
        net.feed(zaun_community_engine::transport::Inbound::Text(
            d.tref.clone(),
            "hello?".into(),
        ));
    }
    d.pull(&mut net);
    assert_eq!(d.notices.len(), 1);
}

#[test]
fn only_the_key_the_descriptor_names_can_create_the_community() {
    let mut net = Net::new();
    let mut thief = net.connect("thief");
    thief.hello(&mut net, None);
    let rightful = SecretKey::generate().unwrap();
    let now = net.clock_now();
    let g = genesis(
        &net.host_public_key(),
        &rightful.public_key(),
        "Stolen",
        now,
    );
    let reg = registration(
        &thief.key,
        Purpose::CreateCommunity,
        g.community_id,
        thief.host_id.unwrap(),
        thief.challenge.unwrap(),
        now,
    );
    let body = json!({
        "descriptor": g.descriptor, "delegation": g.delegation,
        "member_public_key": thief.key.public_key(), "registration": reg,
        "profile": { "display_name": "thief" },
    });
    let resp = thief.call_with(
        &mut net,
        "community.create",
        RequestId::random().unwrap(),
        Some(g.community_id),
        None,
        &body,
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "member_public_key");
}

/// A `session.hello` sent again with the same `request_id` and body (a client's retry while
/// a large welcome is still on its way, §7.3) gets the same challenge: a registration signed
/// over the first welcome's challenge is accepted. A new hello still gets a new one.
#[test]
fn a_retried_hello_keeps_its_challenge() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Retry", 0);
    let secret = support::invite(&mut net, &mut f.owner);
    let c = f.genesis.community_id;
    let mut m = net.connect("slow relay");
    let hello = json!({
        "versions": { "min": 1, "max": 1 },
        "client_nonce": zaun_community_protocol::ids::Nonce::random().unwrap(),
        "capabilities": ["frag"],
        "community_id": c,
    });
    let rid = RequestId::random().unwrap();
    let first = ok(&m.call_with(&mut net, "session.hello", rid, Some(c), None, &hello));
    // A resend while the welcome is still on its way is not answered again.
    net.advance(2_000);
    let text = m.envelope("session.hello", rid, Some(c), None, &hello);
    let before = m.messages;
    m.send_text(&mut net, &text);
    assert_eq!(
        m.messages, before,
        "a second welcome while the first is on its way"
    );
    // A later one is, with the same challenge.
    net.advance(REPEAT_QUIET_MS);
    let again = ok(&m.call_with(&mut net, "session.hello", rid, Some(c), None, &hello));
    assert_eq!(again["host_challenge"], first["host_challenge"]);

    let challenge = serde_json::from_value(first["host_challenge"].clone()).unwrap();
    let host = serde_json::from_value(first["host_id"].clone()).unwrap();
    let reg = registration(
        &m.key,
        Purpose::JoinByInvitation,
        c,
        host,
        challenge,
        net.clock_now(),
    );
    let body = json!({
        "invite_secret": secret, "member_public_key": m.key.public_key(),
        "registration": reg, "profile": { "display_name": "late" },
    });
    ok(&m.call_with(
        &mut net,
        "invite.redeem",
        RequestId::random().unwrap(),
        Some(c),
        None,
        &body,
    ));

    // A new hello (new request id and nonce) on another connection: a new challenge, and the
    // old one is not accepted there.
    let mut n = net.connect("fresh");
    let other = n.hello(&mut net, Some(c));
    assert_ne!(other["host_challenge"], first["host_challenge"]);
    let n2 = SecretKey::generate().unwrap();
    let reg = registration(
        &n2,
        Purpose::JoinByInvitation,
        c,
        host,
        challenge,
        net.clock_now(),
    );
    let body = json!({
        "invite_secret": secret, "member_public_key": n2.public_key(),
        "registration": reg, "profile": { "display_name": "stale" },
    });
    let stale = n.call_with(
        &mut net,
        "invite.redeem",
        RequestId::random().unwrap(),
        Some(c),
        None,
        &body,
    );
    assert_eq!(code(&stale), "INVALID_SIGNATURE");
}

/// The same request id with a different body (another nonce) is a new hello: it gets a new
/// challenge, and the first one is no longer the connection's.
#[test]
fn a_hello_with_a_new_nonce_gets_a_new_challenge() {
    let mut net = Net::new();
    let mut m = net.connect("renewer");
    let rid = RequestId::random().unwrap();
    let body = |n| json!({ "versions": { "min": 1, "max": 1 }, "client_nonce": n, "capabilities": [], "community_id": null });
    let nonce = zaun_community_protocol::ids::Nonce::random;
    let a = ok(&m.call_with(
        &mut net,
        "session.hello",
        rid,
        None,
        None,
        &body(nonce().unwrap()),
    ));
    let b = ok(&m.call_with(
        &mut net,
        "session.hello",
        rid,
        None,
        None,
        &body(nonce().unwrap()),
    ));
    assert_ne!(a["host_challenge"], b["host_challenge"]);
    let c = m.hello(&mut net, None);
    assert_ne!(c["host_challenge"], b["host_challenge"]);
}
