//! `membership.request` (specification §8.9, §6.1): open admission, the single
//! `ADMISSION_CLOSED` code, lockdowns and the resulting state.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{open_community, request};
use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

#[test]
fn invitation_only_communities_refuse_requests() {
    let mut net = Net::new();
    let f = community(&mut net, "Closed", 0);
    let mut c = net.connect("applicant");
    let resp = request(&mut net, &mut c, f.genesis.community_id, None);
    assert_eq!(code(&resp), "ADMISSION_CLOSED");
    // An unknown community gives the same code (no oracle).
    let other = membership_kit::genesis(&net, &c, Mode::Open, Level::None).community_id;
    let mut d = net.connect("applicant-2");
    assert_eq!(
        code(&request(&mut net, &mut d, other, None)),
        "ADMISSION_CLOSED"
    );
}

#[test]
fn open_admission_binds_an_active_member_who_is_announced() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::Open, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("a");
    let body = ok(&request(&mut net, &mut a, c, None));
    assert_eq!(body["state"]["t"], "active");
    assert_eq!(body["community_id"], json!(c));
    assert!(
        body["cursors"]["channels"]
            .as_array()
            .is_some_and(|l| !l.is_empty())
    );
    owner.pull(&mut net);
    assert_eq!(owner.events_of("member.joined").len(), 1);
    ok(&a.call(&mut net, "community.get", None, json!({})));
    // A bound connection cannot request again; the same key on a new connection conflicts.
    let again = request(&mut net, &mut a, c, None);
    assert_eq!(code(&again), "CONFLICT");
    let mut twin = net.connect("a-twin");
    twin.key = zaun_community_protocol::crypto::SecretKey::from_bytes(a.key.expose_secret());
    assert_eq!(code(&request(&mut net, &mut twin, c, None)), "CONFLICT");
}

#[test]
fn probation_presets_give_probation() {
    let mut net = Net::new();
    let (owner, _) = open_community(&mut net, Mode::Open, Level::Low);
    let mut a = net.connect("a");
    let body = ok(&request(&mut net, &mut a, owner.community.unwrap(), None));
    assert_eq!(body["state"]["t"], "probation");
}

#[test]
fn approval_mode_queues_the_request_for_approvers_only() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::ApprovalRequired, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("a");
    let body = ok(&request(&mut net, &mut a, c, Some("hello mods")));
    assert_eq!(body["state"]["t"], "pending");
    owner.pull(&mut net);
    let requested = owner.events_of("membership.requested");
    assert_eq!(requested.len(), 1);
    assert_eq!(requested[0]["body"]["note"], "hello mods");
    assert_eq!(requested[0]["body"]["admission"]["via"], "request");
    // Pending: summary policy allowed, posting is not.
    let policy = ok(&a.call(&mut net, "admission.policy.get", None, json!({})));
    assert_eq!(policy["summary"]["open"], true);
    assert!(policy.get("policy").is_none());
    let send = a.call(&mut net, "message.send", None, json!({ "content": "hi" }));
    assert_eq!(code(&send), "PENDING_APPROVAL");
}

#[test]
fn banned_keys_and_paused_joins_get_admission_closed() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::Open, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, c, None));
    let ban = json!({ "member_id": a.member, "delete_messages_s": 0 });
    ok(&owner.call(&mut net, "member.ban", None, ban));
    let mut again = net.connect("a-again");
    again.key = zaun_community_protocol::crypto::SecretKey::from_bytes(a.key.expose_secret());
    assert_eq!(
        code(&request(&mut net, &mut again, c, None)),
        "ADMISSION_CLOSED"
    );

    let pause = json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 600 });
    ok(&owner.call(&mut net, "moderation.lockdown.enable", None, pause));
    let mut b = net.connect("b");
    assert_eq!(
        code(&request(&mut net, &mut b, c, None)),
        "ADMISSION_CLOSED"
    );
    let approval = json!({ "restrictions": [{ "t": "require_approval" }], "expires_in_s": 600 });
    ok(&owner.call(&mut net, "moderation.lockdown.enable", None, approval));
    let mut d = net.connect("d");
    assert_eq!(
        ok(&request(&mut net, &mut d, c, None))["state"]["t"],
        "pending"
    );
}
