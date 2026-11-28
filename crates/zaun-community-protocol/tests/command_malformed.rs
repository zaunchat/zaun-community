//! Malformed command bodies are BAD_REQUEST naming the top-level field; `null` and absent
//! differ in updates.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::command::{BodyError, Command};

fn field_of(name: &str, body: &str) -> Option<String> {
    match Command::parse(name, body) {
        Err(BodyError::BadRequest { field, .. }) => field,
        other => panic!("{name} {body}: expected BAD_REQUEST, got {other:?}"),
    }
}

#[test]
fn malformed_bodies_blame_the_field() {
    let cases = [
        ("message.send", "{}", Some("content")),
        ("message.send", r#"{"content": 5}"#, Some("content")),
        (
            "message.send",
            r#"{"content": "hi", "reply_to": "nope"}"#,
            Some("reply_to"),
        ),
        (
            "message.send",
            r#"{"content": "hi", "mentions": {"everyone": false, "members": []}}"#,
            Some("mentions"),
        ),
        (
            "message.edit",
            r#"{"message_id": "AAAAAAAAAAAAAAAAAAAAAA==", "content": "x"}"#,
            Some("message_id"),
        ),
        (
            "member.get",
            r#"{"member_id": "Kc9vQ1uN2mR8sT0pW4yZ6A", "member_id": "Kc9vQ1uN2mR8sT0pW4yZ6A"}"#,
            Some("member_id"),
        ),
        ("member.list", r#"{"limit": -1}"#, Some("limit")),
        ("member.list", r#"{"limit": 1.5}"#, Some("limit")),
        (
            "role.create",
            r#"{"name": "r", "permissions": 1}"#,
            Some("permissions"),
        ),
        (
            "role.create",
            r#"{"name": "r", "permissions": "01"}"#,
            Some("permissions"),
        ),
        (
            "channel.create",
            r#"{"kind": "text", "name": "n"}"#,
            Some("kind"),
        ),
        (
            "channel.create",
            r#"{"kind": {"t": "podcast"}, "name": "n"}"#,
            Some("kind"),
        ),
        (
            "member.timeout",
            r#"{"member_id": "Kc9vQ1uN2mR8sT0pW4yZ6A"}"#,
            Some("until"),
        ),
        ("invite.create", r#"{"max_uses": 1}"#, Some("expires_in_s")),
        (
            "channel.reorder",
            r#"{"positions": [{"channel_id": "Kc9vQ1uN2mR8sT0pW4yZ6A", "position": 1}]}"#,
            Some("positions"),
        ),
        (
            "session.hello",
            r#"{"versions": {"min": 1, "max": 1}, "client_nonce": "x", "capabilities": [], "community_id": null}"#,
            Some("client_nonce"),
        ),
        (
            "sync.events",
            r#"{"stream": "live", "after": 0, "limit": 1}"#,
            Some("stream"),
        ),
        ("message.send", "[\"hi\"]", None),
        ("message.send", "null", None),
        ("message.send", "\"hi\"", None),
        ("message.send", "{", None),
        ("message.send", "", None),
    ];
    for (name, body, field) in cases {
        assert_eq!(field_of(name, body).as_deref(), field, "{name} {body}");
    }
}

#[test]
fn null_and_absent_differ_in_updates() {
    let topic = |body: &str| match Command::parse("channel.update", body).unwrap() {
        Command::ChannelUpdate(u) => u.topic,
        _ => unreachable!(),
    };
    use zaun_community_protocol::json::Patch;
    assert_eq!(topic(r#"{"topic": null}"#), Patch::Clear);
    assert_eq!(
        topic(r#"{"topic": "t", "name": "n"}"#),
        Patch::Set("t".into())
    );
    assert_eq!(topic(r#"{"name": "n"}"#), Patch::Keep);
    for (name, body, field) in [
        ("channel.update", r#"{"name": null}"#, "name"),
        ("channel.update", r#"{"slowmode_s": null}"#, "slowmode_s"),
        (
            "role.update",
            r#"{"role_id": "Kc9vQ1uN2mR8sT0pW4yZ6A", "hoist": null}"#,
            "hoist",
        ),
        (
            "community.update",
            r#"{"default_slowmode_s": null}"#,
            "default_slowmode_s",
        ),
        (
            "admission.policy.update",
            r#"{"requires_approval": null}"#,
            "requires_approval",
        ),
        ("channel.update", "{}", "body"),
        (
            "role.update",
            r#"{"role_id": "Kc9vQ1uN2mR8sT0pW4yZ6A"}"#,
            "body",
        ),
    ] {
        assert_eq!(
            field_of(name, body).as_deref(),
            Some(field),
            "{name} {body}"
        );
    }
}
