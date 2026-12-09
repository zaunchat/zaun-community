//! Host timers driven by `tick` with a `ManualClock` (specification §6.4, §8.9, §8.10):
//! probation end, pending expiry, suspension end and lockdown expiry.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{count, open_community, request, state_of};
use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;

#[test]
fn probation_ends_only_after_the_period_and_some_activity() {
    let mut net = Net::new();
    // `low`: one hour of probation, at least one message or reaction.
    let (mut owner, general) = open_community(&mut net, Mode::Open, Level::Low);
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, owner.community.unwrap(), None));
    assert_eq!(state_of(&mut net, &mut a), "probation");
    net.advance(HOUR + 1_000);
    assert_eq!(
        state_of(&mut net, &mut a),
        "probation",
        "time alone never promotes"
    );
    let ch = Some(serde_json::from_value(general).unwrap());
    ok(&a.call(&mut net, "message.send", ch, json!({ "content": "hello" })));
    net.advance(11 * 60_000);
    assert_eq!(state_of(&mut net, &mut a), "active");
    // The subject missed the live push while inactive; its member stream has the update.
    let resumed = ok(&a.call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [] }),
    ));
    let updates: Vec<_> = resumed["member"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "membership.updated")
        .cloned()
        .collect();
    assert_eq!(updates.last().unwrap()["body"]["state"]["t"], "active");
    assert_eq!(updates.last().unwrap()["actor_id"], json!(null));
    let audit = ok(&owner.call(
        &mut net,
        "audit.list",
        None,
        json!({ "limit": 10, "action": "membership.probation_end" }),
    ));
    assert_eq!(audit["entries"].as_array().unwrap().len(), 1);
    assert_eq!(audit["entries"][0]["target"]["c"], json!(a.member));
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn pending_requests_expire_and_end_the_binding() {
    let mut net = Net::new();
    let (owner, _) = open_community(&mut net, Mode::ApprovalRequired, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, c, None));
    net.advance(7 * DAY - 1_000);
    assert_eq!(
        count(&net, "SELECT count(*) FROM members WHERE state = 'pending'"),
        1
    );
    net.advance(2_000);
    assert_eq!(
        count(&net, "SELECT count(*) FROM members WHERE state = 'pending'"),
        0
    );
    assert_eq!(count(&net, "SELECT count(*) FROM membership_requests"), 0);
    a.pull(&mut net);
    assert_eq!(
        a.events_of("member.removed")[0]["body"]["reason"]["t"],
        "expired"
    );
    assert_eq!(
        code(&a.call(&mut net, "community.get", None, json!({}))),
        "NOT_BOUND"
    );
    assert!(net.engine.take_diagnostics().is_empty());
    // The key is free to ask again on a new connection.
    let mut again = net.connect("a-again");
    again.key = zaun_community_protocol::crypto::SecretKey::from_bytes(a.key.expose_secret());
    assert_eq!(
        ok(&request(&mut net, &mut again, c, None))["state"]["t"],
        "pending"
    );
}

#[test]
fn a_suspension_with_until_ends_by_itself() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::Open, Level::None);
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, owner.community.unwrap(), None));
    let until = net.clock_now() + HOUR;
    let body = json!({ "member_id": a.member, "until": until });
    ok(&owner.call(&mut net, "membership.suspend", None, body));
    net.advance(HOUR - 1_000);
    assert_eq!(
        code(&a.call(&mut net, "message.history", None, json!({ "limit": 1 }))),
        "SUSPENDED"
    );
    net.advance(2_000);
    assert_eq!(state_of(&mut net, &mut a), "active");
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn a_short_lockdown_expires_by_tick_and_members_learn_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Lock", 1);
    let body = json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 60 });
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.enable", None, body));
    let active = ok(&f.members[0].call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert_eq!(active["lockdown"]["active"], true);
    net.advance(61_000);
    f.members[0].pull(&mut net);
    let updates = f.members[0].events_of("moderation.lockdown.updated");
    assert_eq!(updates.last().unwrap()["body"]["active"], false);
    let none = ok(&f.members[0].call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert!(none["lockdown"].is_null());
    assert!(net.engine.take_diagnostics().is_empty());
}
