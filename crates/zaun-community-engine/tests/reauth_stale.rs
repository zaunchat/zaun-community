//! `migration.reauth` and a binding nobody uses any more (§8.9, S5): a connection not seen
//! (no hello) for more than 30 days is replaced; a fresher one still refuses the reauth.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::service::REAUTH_STALE_MS;
use zaun_community_engine::transport::{Control, Inbound};
use zaun_community_protocol::client::member::{ReauthTarget, reauth_body};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{CommunityId, RequestId};

const DAY: u64 = 24 * 3_600_000;

/// A new connection proving `key` for `c` with `migration.reauth`.
fn reauth(net: &mut Net, name: &str, key: &SecretKey, c: CommunityId) -> (Client, Value) {
    let mut client = Client::new(name);
    client.key = SecretKey::from_bytes(key.expose_secret());
    net.feed(Inbound::Opened(client.tref.clone()));
    client.hello(net, Some(c));
    let target = ReauthTarget {
        community_id: c,
        host_id: client.host_id.unwrap(),
        delegation_epoch: 1,
        host_challenge: client.challenge.unwrap(),
    };
    let body = reauth_body(&client.key, target, net.clock_now()).unwrap();
    let resp = client.call_with(
        net,
        "migration.reauth",
        RequestId::random().unwrap(),
        Some(c),
        None,
        &serde_json::to_value(&body).unwrap(),
    );
    if resp["ok"] == true {
        client.community = Some(c);
        client.member = Some(serde_json::from_value(resp["body"]["member_id"].clone()).unwrap());
    }
    (client, resp)
}

fn closed(net: &Net, who: &Client) -> bool {
    net.transport
        .controls
        .iter()
        .any(|c| matches!(c, Control::Close(t) if *t == who.tref))
}

#[test]
fn a_binding_seen_within_thirty_days_refuses_the_reauth() {
    let mut net = Net::new();
    let mut f = community(&mut net, "fresh", 1);
    let c = f.genesis.community_id;
    let key = SecretKey::from_bytes(f.members[0].key.expose_secret());
    net.advance(REAUTH_STALE_MS);
    let (_, resp) = reauth(&mut net, "second", &key, c);
    assert_eq!(code(&resp), "CONFLICT");
    assert_eq!(resp["error"]["reason"], "already_bound");
    assert!(!closed(&net, &f.members[0]));
    // The member's own connection still works.
    f.members[0].hello(&mut net, Some(c));
}

#[test]
fn a_hello_keeps_an_old_binding_fresh() {
    let mut net = Net::new();
    let mut f = community(&mut net, "kept", 1);
    let c = f.genesis.community_id;
    let key = SecretKey::from_bytes(f.members[0].key.expose_secret());
    // Bound more than 30 days ago, but its client said hello yesterday.
    net.advance(REAUTH_STALE_MS);
    f.members[0].hello(&mut net, Some(c));
    net.advance(2 * DAY);
    let (_, resp) = reauth(&mut net, "second", &key, c);
    assert_eq!(code(&resp), "CONFLICT");
    assert!(!closed(&net, &f.members[0]));
}

#[test]
fn a_binding_unseen_for_more_than_thirty_days_is_replaced_and_closed() {
    let mut net = Net::new();
    let mut f = community(&mut net, "stale", 1);
    let c = f.genesis.community_id;
    let old_member = f.members[0].member.unwrap();
    let key = SecretKey::from_bytes(f.members[0].key.expose_secret());
    net.advance(REAUTH_STALE_MS + 1);
    let (mut new, resp) = reauth(&mut net, "second", &key, c);
    let body = ok(&resp);
    assert_eq!(body["member_id"], json!(old_member));
    assert!(
        closed(&net, &f.members[0]),
        "the stale connection is closed"
    );
    // Events reach the new connection, and none goes to the old one.
    net.transport.take_for(&f.members[0].tref);
    let general = f.general;
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "after the move" }),
    ));
    new.ack(&mut net);
    net.advance(1_000);
    new.pull(&mut net);
    assert!(
        new.events.iter().any(|e| e["type"] == "message.created"),
        "{:?}",
        new.events
    );
    assert!(net.transport.take_for(&f.members[0].tref).is_empty());
}
