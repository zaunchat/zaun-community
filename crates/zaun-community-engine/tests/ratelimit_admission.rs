//! Admission rate limits (specification §6.1, §8.9, §12; `schema.md` "Rate limits"): the
//! aggregate scopes bound fresh identities, the persisted join rate survives a restart, and
//! the pending cap refuses before anything is stored.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{count, open_community, request};
use serde_json::json;
use support::{Net, code, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

#[test]
fn an_aggregate_limit_bounds_many_fresh_identities() {
    let mut net = Net::new();
    let (owner, _) = open_community(&mut net, Mode::Open, Level::None);
    let c = owner.community.unwrap();
    net.engine
        .set_rate_limit("community.membership_request", 3, 60_000);
    let mut results = Vec::new();
    for i in 0..5 {
        let mut fresh = net.connect(&format!("fresh{i}"));
        results.push(request(&mut net, &mut fresh, c, None));
    }
    assert!(results[..3].iter().all(|r| r["ok"] == true));
    for r in &results[3..] {
        assert_eq!(r["error"]["scope"], "community");
        assert_eq!(r["error"]["category"], "membership_request");
    }
    // Refused attempts allocated nothing.
    assert_eq!(count(&net, "SELECT count(*) FROM members"), 4);
}

#[test]
fn the_persisted_join_rate_survives_a_restart() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::Open, Level::None);
    let c = owner.community.unwrap();
    ok(&owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "join_rate": { "per_hour": 2 } }),
    ));
    for i in 0..2 {
        let mut fresh = net.connect(&format!("j{i}"));
        ok(&request(&mut net, &mut fresh, c, None));
    }
    net.restart();
    let mut late = net.connect("late");
    let r = request(&mut net, &mut late, c, None);
    assert_eq!(code(&r), "RATE_LIMITED");
    assert_eq!(r["error"]["scope"], "community");
    assert_eq!(
        count(
            &net,
            "SELECT count FROM rate_counters WHERE scope = 'admission_community'"
        ),
        2
    );
    net.advance(3_600_000);
    ok(&request(&mut net, &mut late, c, None));
}

#[test]
fn the_pending_cap_refuses_before_anything_is_stored() {
    let mut net = Net::new();
    let (_owner, _) = open_community(&mut net, Mode::ApprovalRequired, Level::None);
    let c = _owner.community.unwrap();
    membership_kit::exec(&net, "UPDATE admission_policy SET pending_cap = 2");
    for i in 0..2 {
        let mut a = net.connect(&format!("p{i}"));
        ok(&request(&mut net, &mut a, c, None));
    }
    let mut over = net.connect("over");
    let r = request(&mut net, &mut over, c, None);
    assert_eq!(code(&r), "RATE_LIMITED");
    assert_eq!(
        (r["error"]["scope"].clone(), r["error"]["category"].clone()),
        (json!("community"), json!("membership_request"))
    );
    assert_eq!(
        count(&net, "SELECT count(*) FROM members WHERE state = 'pending'"),
        2
    );
}
