//! §7.3: mutating classification, body hash over received text, replay decisions, recording.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;

use serde_json::value::RawValue;
use zaun_community_protocol::envelope::{
    BodyHash, ErrorBody, IdempotencyKey, Reason, Replay, ResponseEnvelope, is_mutating,
    is_recorded, parse_command, replay,
};
use zaun_community_protocol::ids::{CommunityId, MemberId, RequestId};

#[test]
fn read_only_commands_per_the_documented_rule() {
    for kind in [
        "session.hello",
        "community.get",
        "community.icon.get",
        "admission.policy.get",
        "member.get",
        "member.list",
        "invite.list",
        "report.get",
        "report.list",
        "moderation.lockdown.get",
        "message.history",
        "message.search",
        "audit.list",
        "sync.ack",
        "sync.events",
        "sync.resume",
        "sync.snapshot",
        "signal.typing",
        "signal.presence",
    ] {
        assert!(!is_mutating(kind), "{kind}");
    }
    for kind in [
        "community.create",
        "community.update",
        "community.leave",
        "community.descriptor.publish",
        "channel.create",
        "message.send",
        "message.edit",
        "reaction.add",
        "invite.redeem",
        "member.ban",
        "role.reorder",
        "membership.request",
        "moderation.lockdown.enable",
        "report.create",
        "unknown.command",
    ] {
        assert!(is_mutating(kind), "{kind}");
    }
    for kind in [
        "member.bans",
        "membership.pending",
        "invite.uses",
        "community.rotations",
    ] {
        assert!(!is_mutating(kind), "{kind}");
    }
}

fn envelope(body: &str) -> String {
    format!(
        r#"{{"v":1,"type":"message.send","request_id":"q8c2mD3nXyQe7pLs1aB0vw","body":{body}}}"#
    )
}

#[test]
fn body_hash_is_over_the_received_text() {
    // SHA3-256("") from FIPS 202 test vectors.
    let empty = "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a";
    let hex: String = BodyHash::of_text("")
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hex, empty);

    let compact = r#"{"content":"Hello","reply_to":null}"#;
    let spaced = r#"{ "content": "Hello", "reply_to": null }"#;
    let reordered = r#"{"reply_to":null,"content":"Hello"}"#;
    let hash = |b: &str| parse_command(&envelope(b), Some(1)).unwrap().body_hash();
    assert_eq!(
        hash(compact),
        hash(compact),
        "byte-identical text, stable hash"
    );
    assert_eq!(hash(compact), BodyHash::of_text(compact));
    assert_eq!(hash(spaced), BodyHash::of_text(spaced));
    let raw: Box<RawValue> = serde_json::from_str(compact).unwrap();
    assert_eq!(BodyHash::of(&raw), hash(compact));
    let distinct: HashSet<_> = [compact, spaced, reordered].map(hash).into_iter().collect();
    assert_eq!(distinct.len(), 3, "reformatted JSON hashes differently");
    // Surrounding whitespace is not part of the value's text.
    assert_eq!(hash(&format!("  {compact}\n")), hash(compact));
    assert_eq!(
        BodyHash::from_bytes(*hash(compact).as_bytes()),
        hash(compact)
    );
}

#[test]
fn replay_resends_only_identical_type_and_body() {
    let a = BodyHash::of_text("{}");
    let b = BodyHash::of_text("{ }");
    assert_eq!(
        replay("message.send", &a, "message.send", &a),
        Replay::Resend
    );
    assert_eq!(
        replay("message.send", &a, "message.send", &b),
        Replay::Conflict
    );
    assert_eq!(
        replay("message.send", &a, "message.edit", &a),
        Replay::Conflict
    );
    let conflict = serde_json::to_string(&ErrorBody::conflict(Reason::RequestIdReused)).unwrap();
    assert!(conflict.contains(r#""reason":"request_id_reused""#));
}

#[test]
fn keys_and_recording() {
    let request_id = RequestId::from_bytes([1; 16]);
    let bound = IdempotencyKey::<u64>::Bound {
        community_id: CommunityId::from_bytes([2; 32]),
        member_id: MemberId::from_bytes([3; 16]),
        request_id,
    };
    let unbound = IdempotencyKey::Unbound {
        connection: 7u64,
        request_id,
    };
    let set: HashSet<_> = [bound.clone(), bound, unbound].into_iter().collect();
    assert_eq!(set.len(), 2);

    let ok = ResponseEnvelope::ok_json(request_id, &serde_json::json!({})).unwrap();
    assert!(is_recorded(&ok));
    assert!(is_recorded(&ResponseEnvelope::error(
        Some(request_id),
        ErrorBody::not_found()
    )));
    assert!(!is_recorded(&ResponseEnvelope::error(
        Some(request_id),
        ErrorBody::internal()
    )));
}
