//! `membership.approve`, `.reject`, `.pending`, `.suspend`, `.restore` (specification §8.9).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{open_community, request, state_of};
use serde_json::{Value, json};
use support::{Client, Net, code, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

fn queue(net: &mut Net, n: usize, level: Level) -> (Client, Vec<Client>) {
    let (owner, _) = open_community(net, Mode::ApprovalRequired, level);
    let c = owner.community.unwrap();
    let mut out = Vec::new();
    for i in 0..n {
        let mut a = net.connect(&format!("a{i}"));
        ok(&request(net, &mut a, c, Some(&format!("note {i}"))));
        out.push(a);
    }
    (owner, out)
}

fn subject(who: &Client) -> Value {
    json!({ "member_id": who.member })
}

#[test]
fn pending_lists_the_queue_in_pages() {
    let mut net = Net::new();
    let (mut owner, applicants) = queue(&mut net, 3, Level::None);
    let first = ok(&owner.call(&mut net, "membership.pending", None, json!({ "limit": 2 })));
    assert_eq!(first["members"].as_array().unwrap().len(), 2);
    assert_eq!(first["members"][0]["state"]["t"], "pending");
    assert!(
        first["members"][0]["note"]
            .as_str()
            .unwrap()
            .starts_with("note ")
    );
    let after = first["next"].clone();
    let rest = ok(&owner.call(
        &mut net,
        "membership.pending",
        None,
        json!({ "limit": 2, "after": after }),
    ));
    assert_eq!(rest["members"].as_array().unwrap().len(), 1);
    assert!(rest.get("next").is_none());
    assert_eq!(applicants.len(), 3);
}

#[test]
fn approve_admits_with_probation_then_ends_it() {
    let mut net = Net::new();
    let (mut owner, mut a) = queue(&mut net, 1, Level::Low);
    let mut a = a.remove(0);
    let member = ok(&owner.call(&mut net, "membership.approve", None, subject(&a)));
    assert_eq!(member["state"]["t"], "probation");
    assert_eq!(member["admission"]["approved_by"], json!(owner.member));
    a.pull(&mut net);
    assert_eq!(
        a.events_of("membership.updated")[0]["body"]["state"]["t"],
        "probation"
    );
    assert_eq!(state_of(&mut net, &mut a), "probation");
    let done = ok(&owner.call(&mut net, "membership.approve", None, subject(&a)));
    assert_eq!(done["state"]["t"], "active");
    let again = owner.call(&mut net, "membership.approve", None, subject(&a));
    assert_eq!(code(&again), "CONFLICT");
    // The new member cannot approve anyone.
    let none = a.call(&mut net, "membership.approve", None, subject(&owner));
    assert_eq!(code(&none), "FORBIDDEN");
}

#[test]
fn skip_probation_goes_straight_to_active() {
    let mut net = Net::new();
    let (mut owner, a) = queue(&mut net, 1, Level::Low);
    let body = json!({ "member_id": a[0].member, "skip_probation": true });
    assert_eq!(
        ok(&owner.call(&mut net, "membership.approve", None, body))["state"]["t"],
        "active"
    );
}

#[test]
fn reject_ends_the_binding_and_tells_the_subject() {
    let mut net = Net::new();
    let (mut owner, mut a) = queue(&mut net, 1, Level::None);
    let mut a = a.remove(0);
    ok(&owner.call(
        &mut net,
        "membership.reject",
        None,
        json!({ "member_id": a.member, "reason": "no" }),
    ));
    a.pull(&mut net);
    let removed = a.events_of("member.removed");
    assert_eq!(removed[0]["body"]["reason"]["t"], "rejected");
    assert_eq!(
        code(&a.call(&mut net, "community.get", None, json!({}))),
        "NOT_BOUND"
    );
    // The moderator's own connection is untouched.
    ok(&owner.call(&mut net, "community.get", None, json!({})));
    let twice = owner.call(&mut net, "membership.reject", None, subject(&a));
    assert_eq!(code(&twice), "CONFLICT");
    let unknown = json!({ "member_id": "AAAAAAAAAAAAAAAAAAAAAA" });
    assert_eq!(
        code(&owner.call(&mut net, "membership.reject", None, unknown)),
        "NOT_FOUND"
    );
}

#[test]
fn suspend_and_restore() {
    let mut net = Net::new();
    let (mut owner, general) = open_community(&mut net, Mode::Open, Level::None);
    let c = owner.community.unwrap();
    let (mut a, mut b) = (net.connect("a"), net.connect("b"));
    ok(&request(&mut net, &mut a, c, None));
    ok(&request(&mut net, &mut b, c, None));
    let ch = Some(serde_json::from_value(general).unwrap());
    let s = ok(&owner.call(
        &mut net,
        "membership.suspend",
        None,
        json!({ "member_id": a.member, "reason": "cool off" }),
    ));
    assert_eq!(s["state"]["t"], "suspended");
    let sent = a.call(&mut net, "message.send", ch, json!({ "content": "hi" }));
    assert_eq!(code(&sent), "SUSPENDED");
    ok(&a.call(&mut net, "community.get", None, json!({})));
    assert_eq!(
        code(&b.call(&mut net, "membership.suspend", None, subject(&a))),
        "FORBIDDEN"
    );
    assert_eq!(
        code(&owner.call(&mut net, "membership.suspend", None, subject(&a))),
        "CONFLICT"
    );
    let r = ok(&owner.call(&mut net, "membership.restore", None, subject(&a)));
    assert_eq!(r["state"]["t"], "active");
    ok(&a.call(&mut net, "message.send", ch, json!({ "content": "back" })));
    assert_eq!(
        code(&owner.call(&mut net, "membership.restore", None, subject(&a))),
        "CONFLICT"
    );
    // Nobody suspends the owner.
    let owner_id = subject(&owner);
    assert_eq!(
        code(&owner.call(&mut net, "membership.suspend", None, owner_id)),
        "FORBIDDEN"
    );
}
