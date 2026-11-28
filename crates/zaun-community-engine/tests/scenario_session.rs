//! Scenarios 8, 9 and 10: unbound deadlines, tenant isolation and session errors.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::json;
use support::{Net, code, community, genesis, ok, registration};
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
