//! The per-category rate rules of specification §11 and §12: `interactions` (60 per member
//! per minute), message edits and deletions in the `messages` budget, `profile` changes, the
//! `voice.keys` and per-target `voice.signal` budgets inside `voice`, `hello`, and the
//! community and host aggregates of `history` and `sync`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::ids::{ChannelId, MemberId, RequestId};

/// Calls `kind` until it is refused with `RATE_LIMITED`; how many went through first.
fn until_limited(
    net: &mut Net,
    who: &mut Client,
    kind: &str,
    ch: Option<ChannelId>,
    body: &Value,
) -> (usize, Value) {
    for n in 0..1_000 {
        let r = who.call(net, kind, ch, body.clone());
        if r["ok"] == false && r["error"]["code"] == "RATE_LIMITED" {
            return (n, r);
        }
    }
    panic!("{kind} was never limited");
}

fn limited(r: &Value, scope: &str, category: &str) {
    assert_eq!(code(r), "RATE_LIMITED", "{r}");
    assert_eq!(r["error"]["scope"], scope, "{r}");
    assert_eq!(r["error"]["category"], category, "{r}");
}

#[test]
fn interactions_have_their_own_category() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Ix", 0);
    let ch = Some(f.general);
    let body = json!({"type": 2, "data": {"command_id": b64::encode(&[7u8; 16])}});
    let (n, r) = until_limited(&mut net, &mut f.owner, "interaction.create", ch, &body);
    assert_eq!(n, 60);
    limited(&r, "member", "interactions");
    assert!(
        net.engine
            .set_rate_limit("community.interactions", 10, 60_000)
    );
}

#[test]
fn edits_and_deletions_take_the_message_budget() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Edit", 0);
    let ch = Some(f.general);
    net.engine.set_rate_limit("member.messages", 3, 60_000);
    let sent = ok(&f
        .owner
        .call(&mut net, "message.send", ch, json!({"content": "a"})));
    let id = sent["message_id"].clone();
    ok(&f.owner.call(
        &mut net,
        "message.edit",
        ch,
        json!({"message_id": id, "content": "b"}),
    ));
    ok(&f
        .owner
        .call(&mut net, "message.delete", ch, json!({"message_id": id})));
    let r = f.owner.call(
        &mut net,
        "message.edit",
        ch,
        json!({"message_id": id, "content": "c"}),
    );
    limited(&r, "member", "messages");
}

#[test]
fn profile_changes_are_limited_but_not_a_moderators_renames() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Prof", 1);
    let body = json!({"text": "around"});
    let (n, r) = until_limited(&mut net, &mut f.owner, "member.status.set", None, &body);
    assert_eq!(n, 5);
    limited(&r, "member", "profile");
    let me = f.members[0].member.unwrap();
    let rename = json!({"member_id": me, "display_name": "x"});
    let own = f.members[0].call(&mut net, "member.update", None, rename.clone());
    ok(&own);
    // The owner's own budget is spent, yet renaming someone else still goes through.
    for i in 0..8 {
        let b = json!({"member_id": me, "display_name": format!("n{i}")});
        ok(&f.owner.call(&mut net, "member.update", None, b));
    }
}

#[test]
fn voice_keys_and_signals_have_budgets_inside_voice() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Voice", 0);
    let keys = json!({"epoch": 1, "sender_keys": b64::encode(b"s"),
        "keys": [{"to": MemberId::from_bytes([1; 16]), "wrapped": b64::encode(b"w")}]});
    let (n, r) = until_limited(&mut net, &mut f.owner, "voice.keys", None, &keys);
    assert_eq!(n, 20);
    limited(&r, "member", "voice");
    let signal = |to: u8| {
        json!({"to": MemberId::from_bytes([to; 16]), "voice_session": b64::encode(&[1u8; 16]),
            "data": b64::encode(b"sdp")})
    };
    let (n, r) = until_limited(&mut net, &mut f.owner, "voice.signal", None, &signal(2));
    assert_eq!(n, 60);
    limited(&r, "member", "voice");
    // Another participant has a budget of its own.
    let other = f.owner.call(&mut net, "voice.signal", None, signal(3));
    assert_ne!(other["error"]["code"], "RATE_LIMITED", "{other}");
    assert!(net.engine.set_rate_limit("member_keys.voice", 5, 60_000));
    assert!(net.engine.set_rate_limit("member_target.voice", 5, 60_000));
}

#[test]
fn unbound_hellos_are_limited_per_connection_and_host() {
    let mut net = Net::new();
    let mut c = net.connect("hello");
    for _ in 0..6 {
        c.hello(&mut net, None);
    }
    let body = json!({"versions": {"min": 1, "max": 1},
        "client_nonce": zaun_community_protocol::ids::Nonce::random().unwrap(),
        "capabilities": [], "community_id": null});
    let r = c.call_with(
        &mut net,
        "session.hello",
        RequestId::random().unwrap(),
        None,
        None,
        &body,
    );
    limited(&r, "connection", "hello");
    net.advance(60_000);
    net.engine.set_rate_limit("host.hello", 2, 60_000);
    let mut d = net.connect("other");
    d.hello(&mut net, None);
    let mut e = net.connect("third");
    e.hello(&mut net, None);
    let r = d.call_with(
        &mut net,
        "session.hello",
        RequestId::random().unwrap(),
        None,
        None,
        &body,
    );
    limited(&r, "host", "hello");
}

#[test]
fn history_and_sync_have_community_and_host_aggregates() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Agg", 2);
    net.engine.set_rate_limit("community.sync", 3, 60_000);
    let page = json!({"stream": "member", "after": 0, "limit": 10});
    // Plain members: a moderator (the owner) is not charged this aggregate (F6).
    for _ in 0..2 {
        ok(&f.members[1].call(&mut net, "sync.events", None, page.clone()));
    }
    ok(&f.members[0].call(&mut net, "sync.events", None, page.clone()));
    let r = f.members[0].call(&mut net, "sync.events", None, page);
    limited(&r, "community", "sync");
    // A bound member's ack is never in an aggregate (§10.5).
    let ack = f.members[0].ack(&mut net);
    ok(&ack);

    net.engine.set_rate_limit("host.history", 1, 60_000);
    let h = json!({"limit": 10});
    ok(&f
        .owner
        .call(&mut net, "message.history", Some(f.general), h.clone()));
    let r = f.members[0].call(&mut net, "message.history", Some(f.general), h);
    limited(&r, "host", "history");
}

#[test]
fn a_reconnect_can_page_more_than_sixty_times_a_minute() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Page", 0);
    let page = json!({"stream": "member", "after": 0, "limit": 1});
    for _ in 0..200 {
        net.advance(100);
        ok(&f.owner.call(&mut net, "sync.events", None, page.clone()));
    }
}
