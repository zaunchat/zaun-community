//! `CONFLICT invalid_state` (specification §11), dynamic `UNSUPPORTED_FEATURE` names, and
//! `Command::is_mutating` following §7.3.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{ErrorBody, Reason, is_mutating};
use zaun_community_protocol::permissions::ConflictReason;

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

#[test]
fn invalid_state_is_a_conflict_reason_on_the_wire() {
    assert_eq!(
        serde_json::to_value(Reason::InvalidState).unwrap(),
        json!("invalid_state")
    );
    let back: Reason = serde_json::from_value(json!("invalid_state")).unwrap();
    assert_eq!(back, Reason::InvalidState);
    assert_eq!(
        serde_json::to_value(ErrorBody::conflict(Reason::InvalidState)).unwrap(),
        json!({"code": "CONFLICT", "message": "conflict", "reason": "invalid_state"})
    );
}

#[test]
fn every_conflict_reason_maps_to_a_section_11_reason() {
    for (r, wire) in [
        (ConflictReason::AlreadyMember, "already_member"),
        (ConflictReason::WrongState, "invalid_state"),
    ] {
        assert_eq!(r.wire(), Some(wire));
        let parsed: Reason = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), json!(wire));
    }
}

#[test]
fn unsupported_feature_accepts_static_and_dynamic_names() {
    let fixed = ErrorBody::unsupported_feature("attachments");
    let dynamic = ErrorBody::unsupported_feature(String::from("attachments"));
    assert_eq!(fixed, dynamic);
    assert_eq!(
        serde_json::to_value(&dynamic).unwrap(),
        json!({"code": "UNSUPPORTED_FEATURE", "message": "feature not supported", "feature": "attachments"})
    );
    let name = format!("{}.{}", "verification", "request");
    let e = ErrorBody::unsupported_feature(name);
    assert_eq!(e.extras.feature.as_deref(), Some("verification.request"));
}

fn command(kind: &str, body: &Value) -> Command {
    Command::parse(kind, &body.to_string()).unwrap()
}

#[test]
fn command_is_mutating_matches_the_envelope_rule() {
    let samples = [
        ("member.bans", json!({"limit": 1})),
        ("membership.pending", json!({"limit": 1})),
        ("invite.uses", json!({"invite_id": A, "limit": 1})),
        ("community.rotations", json!({"limit": 1})),
        ("community.get", json!({})),
        ("audit.list", json!({"limit": 1})),
        ("message.history", json!({"limit": 1})),
        ("sync.ack", json!({"member": 1, "channels": []})),
        ("signal.typing", json!({"channel_id": A})),
        ("message.send", json!({"content": "x"})),
        ("community.leave", json!({})),
        ("member.kick", json!({"member_id": A})),
    ];
    for (kind, body) in &samples {
        let c = command(kind, body);
        assert_eq!(c.is_mutating(), is_mutating(kind), "{kind}");
    }
    for kind in [
        "member.bans",
        "membership.pending",
        "invite.uses",
        "community.rotations",
    ] {
        let body = &samples.iter().find(|(k, _)| k == &kind).unwrap().1;
        assert!(!command(kind, body).is_mutating(), "{kind} is read-only");
    }
}
