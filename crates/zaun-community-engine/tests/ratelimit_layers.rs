//! Layered host rate limits (specification §11 `RATE_LIMITED`, §12; ADR-0016 §7): they trip
//! at the configured limit, recover after the window, are not idempotency-recorded, and the
//! aggregate scopes bound floods of fresh identities. A bound member's `sync.ack` skips the
//! host-wide `commands` bucket (§10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::count;
use serde_json::json;
use support::{Net, code, community, invite, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::ids::RequestId;

#[test]
fn member_commands_trip_and_recover_and_are_not_recorded() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cmd", 0);
    net.advance(10_000);
    assert!(net.engine.set_rate_limit("member.commands", 3, 3_000));
    assert!(!net.engine.set_rate_limit("member.nonsense", 3, 3_000));
    for _ in 0..3 {
        ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    }
    let c = f.owner.community;
    let rid = RequestId::random().unwrap();
    let body = json!({ "max_uses": 1, "expires_in_s": 60 });
    let limited = f
        .owner
        .call_with(&mut net, "invite.create", rid, c, None, &body);
    assert_eq!(code(&limited), "RATE_LIMITED");
    assert_eq!(limited["error"]["scope"], "member");
    assert_eq!(limited["error"]["category"], "commands");
    assert_eq!(limited["error"]["retry_after_ms"], 1_000);
    net.advance(1_000);
    // The same request_id now runs: RATE_LIMITED was not recorded (§7.3).
    ok(&f
        .owner
        .call_with(&mut net, "invite.create", rid, c, None, &body));
}

#[test]
fn messages_are_limited_per_member_and_per_channel() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Msg", 2);
    let general = Some(f.general);
    net.engine.set_rate_limit("member.messages", 2, 60_000);
    net.engine.set_rate_limit("channel.messages", 3, 60_000);
    for i in 0..2 {
        ok(&f.members[1].call(
            &mut net,
            "message.send",
            general,
            json!({ "content": format!("o{i}") }),
        ));
    }
    let own = f.members[1].call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "o3" }),
    );
    assert_eq!(
        (code(&own), own["error"]["scope"].clone()),
        ("RATE_LIMITED".into(), json!("member"))
    );
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "m1" }),
    ));
    let chan = f.members[0].call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "m2" }),
    );
    assert_eq!(chan["error"]["scope"], "channel");
    assert_eq!(chan["error"]["category"], "messages");
    assert_eq!(count(&net, "SELECT count(*) FROM messages"), 3);
    net.advance(60_000);
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "m3" }),
    ));
}

#[test]
fn invitations_and_community_creation_have_their_own_limits() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Inv", 0);
    let secret = invite(&mut net, &mut f.owner);
    net.engine.set_rate_limit("invite.invite_redeem", 2, 60_000);
    for i in 0..2 {
        let mut m = net.connect(&format!("r{i}"));
        ok(&m.redeem(&mut net, f.genesis.community_id, &secret, "r"));
    }
    let mut third = net.connect("r3");
    let r = third.redeem(&mut net, f.genesis.community_id, &secret, "r");
    assert_eq!(
        (code(&r), r["error"]["scope"].clone()),
        ("RATE_LIMITED".into(), json!("invite"))
    );

    // The fixture's community already counts once in this hour.
    net.engine
        .set_rate_limit("quota.community_create_host", 2, 3_600_000);
    let mut creator = net.connect("creator");
    let (_, created) = creator.create(&mut net, "Second");
    assert!(created["member_id"].is_string());
    let mut next = net.connect("creator-2");
    next.hello(&mut net, None);
    let g = support::genesis(
        &net.host_public_key(),
        &next.key.public_key(),
        "Third",
        net.clock_now(),
    );
    let reg = support::registration(
        &next.key,
        zaun_community_protocol::signed::Purpose::CreateCommunity,
        g.community_id,
        next.host_id.unwrap(),
        next.challenge.unwrap(),
        net.clock_now(),
    );
    let body = json!({ "descriptor": g.descriptor, "delegation": g.delegation,
        "member_public_key": next.key.public_key(), "registration": reg, "profile": { "display_name": "x" } });
    let r = next.call_with(
        &mut net,
        "community.create",
        RequestId::random().unwrap(),
        Some(g.community_id),
        None,
        &body,
    );
    assert_eq!(
        (r["error"]["scope"].clone(), r["error"]["category"].clone()),
        (json!("host"), json!("community_create"))
    );
}

#[test]
fn unbound_reads_naming_a_community_pass_the_pipeline_and_are_limited_per_connection() {
    let mut net = Net::new();
    let f = community(&mut net, "Rot", 0);
    let c = Some(f.genesis.community_id);
    net.engine.set_rate_limit("connection.commands", 3, 60_000);
    let mut v = net.connect("verifier");
    v.hello(&mut net, c);
    let body = json!({ "limit": 4 });
    let first = v.call_with(
        &mut net,
        "community.rotations",
        RequestId::random().unwrap(),
        c,
        None,
        &body,
    );
    assert_ne!(first["error"]["code"], "NOT_BOUND");
    assert_ne!(first["error"]["code"], "RATE_LIMITED");
    v.call_with(
        &mut net,
        "community.rotations",
        RequestId::random().unwrap(),
        c,
        None,
        &body,
    );
    let third = v.call_with(
        &mut net,
        "community.rotations",
        RequestId::random().unwrap(),
        c,
        None,
        &body,
    );
    assert_eq!(third["error"]["scope"], "connection");
    assert_eq!(third["error"]["category"], "commands");
}

/// `(code, scope, category)` of an error response.
fn refusal(resp: &serde_json::Value) -> (String, serde_json::Value, serde_json::Value) {
    (
        code(resp),
        resp["error"]["scope"].clone(),
        resp["error"]["category"].clone(),
    )
}

#[test]
fn an_ack_is_accepted_with_the_host_commands_bucket_empty_and_lifts_the_stall() {
    let mut net = Net::with_config(EngineConfig {
        in_flight_window: 32,
        creation: CreationPolicy::Open,
        ..EngineConfig::default()
    });
    let mut f = community(&mut net, "AckHost", 1);
    let general = Some(f.general);
    f.members[0].pull(&mut net);
    f.members[0].ack(&mut net); // window: 1 (the ack's response)
    let before = f.members[0].messages;
    for i in 0..31 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            general,
            json!({ "content": format!("m{i}") }),
        ));
    }
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages - before, 31, "window full: stalled");
    net.advance(1_000);
    // One host-wide command per minute, taken by the owner: the host bucket is empty.
    assert!(net.engine.set_rate_limit("host.commands", 1, 60_000));
    ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    let limited = refusal(&f.members[0].call(&mut net, "community.get", None, json!({})));
    let host = ("RATE_LIMITED".to_owned(), json!("host"), json!("commands"));
    assert_eq!(limited, host);
    // The stalled member's acks are still accepted.
    for _ in 0..3 {
        ok(&f.members[0].ack(&mut net));
    }
    let after = refusal(&f.owner.call(&mut net, "community.get", None, json!({})));
    assert_eq!(after, host, "other commands are still refused");
    // One token refills; acks take none of it, so the owner's post gets it and reaches the
    // member, whose stall the accepted ack lifted.
    net.advance(60_000);
    ok(&f.members[0].ack(&mut net));
    ok(&f.members[0].ack(&mut net));
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "after ack" }),
    ));
    f.members[0].pull(&mut net);
    let last = f.members[0].events_of("message.created").pop().unwrap();
    assert_eq!(last["body"]["content"], "after ack");
}

#[test]
fn an_ack_still_counts_against_the_member_commands_bucket() {
    let mut net = Net::new();
    let mut f = community(&mut net, "AckMember", 1);
    net.advance(10_000);
    assert!(net.engine.set_rate_limit("member.commands", 2, 3_600_000));
    ok(&f.members[0].ack(&mut net));
    ok(&f.members[0].ack(&mut net));
    let limited = refusal(&f.members[0].ack(&mut net));
    assert_eq!(
        limited,
        (
            "RATE_LIMITED".to_owned(),
            json!("member"),
            json!("commands")
        )
    );
}
