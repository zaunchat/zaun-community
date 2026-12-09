//! Refusals of the membership commands (specification §8.9): permissions, unknown members
//! and the expiry of a re-admitted key whose old row is still referenced.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{count, open_community, request};
use serde_json::json;
use support::{Net, code, ok};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

#[test]
fn members_without_the_permissions_are_refused() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, Mode::ApprovalRequired, Level::None);
    let c = owner.community.unwrap();
    let (mut plain, mut waiting) = (net.connect("plain"), net.connect("waiting"));
    ok(&request(&mut net, &mut plain, c, None));
    ok(&owner.call(
        &mut net,
        "membership.approve",
        None,
        json!({ "member_id": plain.member }),
    ));
    ok(&request(&mut net, &mut waiting, c, None));
    let target = json!({ "member_id": waiting.member });
    for (kind, body) in [
        ("membership.pending", json!({ "limit": 10 })),
        ("membership.approve", target.clone()),
        ("membership.reject", target.clone()),
        ("membership.suspend", json!({ "member_id": owner.member })),
        ("membership.restore", json!({ "member_id": owner.member })),
        (
            "admission.policy.update",
            json!({ "requires_approval": false }),
        ),
    ] {
        assert_eq!(
            code(&plain.call(&mut net, kind, None, body)),
            "FORBIDDEN",
            "{kind}"
        );
    }
    // A pending member may read the summary policy, nothing else of this group.
    let queue = waiting.call(&mut net, "membership.pending", None, json!({ "limit": 10 }));
    assert_eq!(code(&queue), "PENDING_APPROVAL");
    let unknown = json!({ "member_id": "AAAAAAAAAAAAAAAAAAAAAA" });
    for kind in [
        "membership.approve",
        "membership.suspend",
        "membership.restore",
    ] {
        assert_eq!(
            code(&owner.call(&mut net, kind, None, unknown.clone())),
            "NOT_FOUND",
            "{kind}"
        );
    }
}

#[test]
fn an_expired_readmission_of_a_referenced_key_returns_to_left() {
    let mut net = Net::new();
    let (mut owner, general) = open_community(&mut net, Mode::ApprovalRequired, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, c, None));
    ok(&owner.call(
        &mut net,
        "membership.approve",
        None,
        json!({ "member_id": a.member }),
    ));
    let ch = Some(serde_json::from_value(general).unwrap());
    ok(&a.call(
        &mut net,
        "message.send",
        ch,
        json!({ "content": "I was here" }),
    ));
    ok(&a.call(&mut net, "community.leave", None, json!({})));
    let mut back = net.connect("a-back");
    back.key = SecretKey::from_bytes(a.key.expose_secret());
    assert_eq!(
        ok(&request(&mut net, &mut back, c, None))["state"]["t"],
        "pending"
    );
    net.advance(7 * 24 * 3_600_000 + 1_000);
    assert_eq!(
        count(&net, "SELECT count(*) FROM members WHERE state = 'left'"),
        1
    );
    assert_eq!(count(&net, "SELECT count(*) FROM membership_requests"), 0);
    assert!(net.engine.take_diagnostics().is_empty());
    back.pull(&mut net);
    assert_eq!(
        back.events_of("member.removed")[0]["body"]["reason"]["t"],
        "expired"
    );
}
