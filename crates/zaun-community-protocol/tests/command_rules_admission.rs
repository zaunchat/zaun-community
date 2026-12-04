//! State-free spec rules for messages, invitations, admission, lockdown and sync, and the
//! scope and idempotency facts the envelope layer needs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::{BodyError, Command};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";
const B: &str = "q8c2mD3nXyQe7pLs1aB0vw";

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn bad(name: &str, body: Value, field: &str) {
    match parse(name, &body) {
        Err(BodyError::BadRequest { field: Some(f), .. }) if f == field => {}
        other => panic!("{name} {body}: expected BAD_REQUEST({field}), got {other:?}"),
    }
}

fn unsupported(name: &str, body: Value, feature: &str) {
    let want = BodyError::UnsupportedFeature {
        feature: feature.into(),
    };
    assert_eq!(parse(name, &body).err(), Some(want), "{name} {body}");
}

fn bits(p: Permissions) -> String {
    p.bits().to_string()
}

#[test]
fn message_rules() {
    let ids: Vec<String> = (0..11)
        .map(|i| zaun_community_protocol::ids::AttachmentId::from_bytes([i; 16]).to_b64())
        .collect();
    assert!(matches!(
        parse(
            "message.send",
            &json!({"content": "hi", "attachments": ids})
        ),
        Err(BodyError::PayloadTooLarge { limit: 10, .. })
    ));
    bad(
        "message.send",
        json!({"content": "hi", "attachments": [ids[0], ids[0]]}),
        "attachments",
    );
    assert!(
        parse(
            "message.send",
            &json!({"content": "hi", "attachments": [ids[0], ids[1]]})
        )
        .is_ok()
    );
    assert!(
        parse(
            "message.send",
            &json!({"content": "hi", "attachments": [{"anything": 1}]})
        )
        .is_err()
    );
    bad(
        "message.send",
        json!({"content": "hi", "mentions": {"everyone": true, "members": [A, A], "roles": []}}),
        "mentions.members",
    );
    bad(
        "message.history",
        json!({"limit": 1, "after": 5, "before": 5}),
        "after",
    );
    parse(
        "message.history",
        &json!({"limit": 1, "after": 4, "before": 5}),
    )
    .unwrap();
}

#[test]
fn invite_admission_and_lockdown_rules() {
    bad(
        "invite.create",
        json!({"max_uses": 1, "expires_in_s": 60, "pre_approved": true, "requires_approval": true}),
        "pre_approved",
    );
    parse("invite.create", &json!({"max_uses": 1, "expires_in_s": 60, "pre_approved": true, "requires_approval": false})).unwrap();
    let view = bits(Permissions::VIEW_CHANNEL);
    let history = bits(Permissions::READ_MESSAGE_HISTORY);
    bad(
        "invite.create",
        json!({"max_uses": 1, "expires_in_s": null, "admission_overrides": {"newcomer_restrictions": view}}),
        "admission_overrides",
    );
    bad(
        "admission.policy.update",
        json!({"newcomer_restrictions": view}),
        "newcomer_restrictions",
    );
    bad(
        "admission.policy.update",
        json!({"newcomer_restrictions": history}),
        "newcomer_restrictions",
    );
    parse(
        "admission.policy.update",
        &json!({"newcomer_restrictions": bits(Permissions::EMBED_LINKS)}),
    )
    .unwrap();
    unsupported(
        "admission.policy.update",
        json!({"verification": [{"t": "captcha"}]}),
        "verification",
    );
    parse("admission.policy.update", &json!({"verification": []})).unwrap();
    bad("admission.policy.update", json!({}), "body");
    bad(
        "moderation.lockdown.enable",
        json!({"restrictions": [], "expires_in_s": 60}),
        "restrictions",
    );
    bad(
        "moderation.lockdown.enable",
        json!({"restrictions": [{"t": "pause_joins"}, {"t": "pause_joins"}], "expires_in_s": 60}),
        "restrictions",
    );
    bad(
        "moderation.lockdown.enable",
        json!({"restrictions": [{"t": "pause_joins"}], "expires_in_s": 60, "newcomer_window_s": 60}),
        "newcomer_window_s",
    );
    bad(
        "moderation.lockdown.enable",
        json!({"restrictions": [{"t": "pause_joins"}]}),
        "expires_in_s",
    );
    bad(
        "audit.list",
        json!({"limit": 1, "action": "member.banned"}),
        "action",
    );
    bad(
        "report.create",
        json!({"category": {"t": "spam"}, "target": {"t": "member", "c": A}, "evidence_message_ids": [B, B]}),
        "evidence_message_ids",
    );
}

#[test]
fn sync_rules() {
    bad(
        "sync.events",
        json!({"stream": "channel", "after": 0, "limit": 1}),
        "channel_id",
    );
    bad(
        "sync.events",
        json!({"stream": "member", "channel_id": A, "after": 0, "limit": 1}),
        "channel_id",
    );
    bad(
        "sync.snapshot",
        json!({"part": "community", "after": A}),
        "after",
    );
    parse(
        "sync.snapshot",
        &json!({"part": "channels", "after": A, "limit": 100}),
    )
    .unwrap();
    bad(
        "sync.ack",
        json!({"member": 0, "channels": [{"channel_id": A, "seq": 1}, {"channel_id": A, "seq": 2}]}),
        "channels",
    );
    bad(
        "session.hello",
        json!({"versions": {"min": 2, "max": 1}, "client_nonce": "A".repeat(43), "capabilities": [], "community_id": null}),
        "versions.max",
    );
    bad(
        "session.hello",
        json!({"versions": {"min": 0, "max": 1}, "client_nonce": "A".repeat(43), "capabilities": [], "community_id": null}),
        "versions.min",
    );
}

#[test]
fn scope_and_idempotency_facts() {
    let typing = parse("signal.typing", &json!({"channel_id": A})).unwrap();
    assert!(typing.is_channel_scoped() && !typing.is_mutating());
    assert_eq!(typing.channel_id().unwrap().to_b64(), A);
    let send = parse("message.send", &json!({"content": "x"})).unwrap();
    assert!(send.is_channel_scoped() && send.is_mutating() && send.channel_id().is_none());
    for (name, body) in [
        ("community.get", json!({})),
        ("audit.list", json!({"limit": 1})),
        ("sync.ack", json!({"member": 1, "channels": []})),
    ] {
        assert!(!parse(name, &body).unwrap().is_mutating(), "{name}");
    }
    assert_eq!(
        zaun_community_protocol::command::max_envelope("community.create"),
        131_072
    );
    assert_eq!(
        zaun_community_protocol::command::max_envelope("message.send"),
        65_536
    );
}

#[test]
fn presence_has_two_forms() {
    let viewing = parse("signal.presence", &json!({"viewing": A})).unwrap();
    let Command::SignalPresence(p) = viewing else {
        panic!("wrong variant")
    };
    assert!(
        p.status.is_none() && matches!(p.viewing, zaun_community_protocol::json::Patch::Set(_))
    );
    let none = parse("signal.presence", &json!({"viewing": null})).unwrap();
    assert!(
        matches!(none, Command::SignalPresence(p) if p.viewing == zaun_community_protocol::json::Patch::Clear)
    );
    parse(
        "signal.presence",
        &json!({"status": {"t": "online"}, "activity": {"type": "playing", "name": "chess"}}),
    )
    .unwrap();
    bad("signal.presence", json!({}), "body");
    bad(
        "signal.presence",
        json!({"activity": {"type": "playing", "name": "chess"}}),
        "body",
    );
}
