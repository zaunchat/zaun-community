//! Event bodies: every catalogue event decodes, unknown types are ignorable, streams follow
//! §9.2.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use serde_json::{Value, json};
use zaun_community_protocol::command::BodyError;
use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::event::{Event, Parsed, VisibilityReason};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn channel() -> Value {
    json!({"channel_id": A, "kind": {"t": "text"}, "name": "general", "topic": null, "parent_id": null,
        "position": 0, "slowmode_s": 0, "locked": false, "retention": {"max_age_s": null, "max_count": null},
        "sync_with_parent": true, "history": {"t": "full"}, "history_rev": 1,
        "distribution": {"t": "direct_simplex"}, "overrides": [], "config": {}})
}

fn samples() -> Vec<(&'static str, Value)> {
    let member = json!({"member_id": A, "display_name": "Ada", "role_ids": [], "joined_at": 1});
    let role = json!({"role_id": A, "name": "r", "color": 255, "hoist": true, "mentionable": false, "position": 2, "permissions": "1"});
    let report = json!({"report_id": A, "category": {"t": "spam"}, "target": {"t": "member", "c": A},
        "evidence": [], "reporter_id": A, "status": "open", "created_at": 1});
    let signed = json!({"bytes": "AA", "sig": "AA"});
    let mut created = channel();
    created["reason"] = json!("access_gained");
    vec![
        (
            "message.created",
            json!({"message_id": A, "author_id": A, "content": "", "kind": "pin", "reference": A}),
        ),
        (
            "message.updated",
            json!({"message_id": A, "content": "hi", "edited_at": 2}),
        ),
        ("message.deleted", json!({"message_id": A})),
        ("messages.bulk_deleted", json!({"message_ids": [A]})),
        (
            "reaction.added",
            json!({"message_id": A, "emoji": "👍", "member_id": A}),
        ),
        (
            "reaction.removed",
            json!({"message_id": A, "emoji": "👍", "member_id": A}),
        ),
        (
            "channel.pins_updated",
            json!({"message_id": A, "pinned": true, "pinned_at": 1, "pinned_by": A}),
        ),
        (
            "community.updated",
            json!({"system_channel_id": null, "default_slowmode_s": 0}),
        ),
        (
            "community.descriptor_updated",
            json!({"descriptor": signed, "delegation": signed}),
        ),
        ("channel.created", created),
        ("channel.updated", channel()),
        (
            "channel.deleted",
            json!({"channel_id": A, "reason": "access_lost"}),
        ),
        (
            "channel.reordered",
            json!({"positions": [{"channel_id": A, "position": 0, "parent_id": null}]}),
        ),
        ("role.created", role.clone()),
        ("role.updated", role),
        ("role.deleted", json!({"role_id": A})),
        (
            "role.reordered",
            json!({"positions": [{"role_id": A, "position": 1}]}),
        ),
        (
            "member.roles_updated",
            json!({"member_id": A, "role_ids": [A]}),
        ),
        ("member.timed_out", json!({"member_id": A, "until": null})),
        ("member.joined", member.clone()),
        ("member.left", json!({"member_id": A})),
        ("member.updated", member.clone()),
        ("member.removed", json!({"reason": {"t": "banned"}})),
        ("member.banned", json!({"member_id": A, "reason": "spam"})),
        ("member.unbanned", json!({"member_id": A})),
        ("invite.created", json!({"invite_id": A, "max_uses": 3})),
        ("invite.used", json!({"invite_id": A, "member_id": A})),
        ("membership.requested", member),
        (
            "membership.updated",
            json!({"member_id": A, "state": {"t": "suspended"}, "until": 9}),
        ),
        (
            "admission.policy.updated",
            json!({"level": {"t": "none"}, "requires_approval": false, "invite_creation": {"t": "active"}, "open": false}),
        ),
        (
            "moderation.lockdown.updated",
            json!({"active": false, "restrictions_affecting_you": [], "expires_at": null}),
        ),
        ("report.created", report.clone()),
        ("report.updated", report),
        (
            "attachment.updated",
            json!({"attachment_id": A, "name": "a.png", "size": 3, "mime": "image/png",
                "sha3_256": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "availability": "stored"}),
        ),
        (
            "voice.joined",
            json!({"channel_id": A, "participant": {"member_id": A, "voice_session": A,
                "key_package": "AQID", "self_mute": false, "self_deaf": false,
                "server_mute": false, "server_deaf": false, "can_speak": true}}),
        ),
        (
            "voice.updated",
            json!({"channel_id": A, "participant": {"member_id": A, "voice_session": A,
                "self_mute": true, "self_deaf": false, "server_mute": false,
                "server_deaf": false, "can_speak": false}}),
        ),
        (
            "voice.left",
            json!({"channel_id": A, "member_id": A, "voice_session": A, "reason": "moved",
                "moved_to": A}),
        ),
        (
            "voice.signal",
            json!({"from": A, "voice_session": A, "data": "AQID"}),
        ),
        (
            "voice.keys",
            json!({"from": A, "voice_session": A, "epoch": 3, "sender_keys": "BAUG",
                "wrapped": "AQID"}),
        ),
        ("voice.keys.request", json!({"from": A, "voice_session": A})),
        (
            "e2ee.committed",
            json!({"epoch": 4, "committer": A, "commit": "AQID"}),
        ),
        (
            "e2ee.welcome",
            json!({"channel_id": A, "epoch": 4, "welcome": "AQID"}),
        ),
        ("e2ee.key_packages.low", json!({"held": 2})),
        (
            "e2ee.roster_due",
            json!({"channel_id": A, "has_group": true, "epoch": 4, "members": [A],
                "add": [{"member_id": A, "key_package": "AQID"}], "remove": []}),
        ),
        ("signal.typing", json!({"channel_id": A, "member_ids": [A]})),
        (
            "signal.presence",
            json!({"presences": [{"member_id": A, "status": {"t": "dnd"}}]}),
        ),
        (
            "bot.updated",
            json!({"bot_id": A, "member_id": A, "app_id": "org.example.ping", "name": "Ping",
                "version": "1.0.0", "publisher": null, "signed": false, "kind": "hosted",
                "state": "enabled", "permissions": "65536", "capabilities": {},
                "installed_at": 1, "installed_by": A, "updated_at": 1, "granted_at": 1}),
        ),
        ("bot.removed", json!({"bot_id": A, "member_id": A})),
        (
            "command.updated",
            json!({"bot_id": A, "commands": [{"command_id": A, "name": "ping", "description": "Ping"}]}),
        ),
        (
            "interaction.created",
            json!({"interaction_id": A, "type": 2, "bot_id": A, "channel_id": A,
                "member": {"member_id": A, "display_name": "x", "role_ids": [], "joined_at": 1},
                "app_permissions": "65537",
                "data": {"command_id": A, "name": "ping", "type": 1}, "created_at": 1}),
        ),
        (
            "interaction.message",
            json!({"interaction_id": A, "op": "deleted"}),
        ),
        (
            "interaction.modal",
            json!({"interaction_id": A, "custom_id": "m", "title": "Feedback", "components": [
                {"type": 18, "label": "Text", "component": {"type": 4, "custom_id": "t", "style": 2}}
            ]}),
        ),
        (
            "interaction.autocomplete",
            json!({"interaction_id": A, "choices": [{"name": "a", "value": "a"}]}),
        ),
        (
            "interaction.failed",
            json!({"interaction_id": A, "reason": "timeout"}),
        ),
        ("dm.created", {
            let mut dm = channel();
            dm["kind"] = json!({"t": "dm"});
            dm["participants"] = json!([A, A]);
            dm
        }),
        ("dm.closed", json!({"channel_id": A})),
        (
            "dm.request.created",
            json!({"request_id": A, "from": A, "to": A, "note": "hi", "kem_pk": "AQI", "sig": "AwQ", "from_key": "AQI", "created_at": 1, "expires_at": 2}),
        ),
        (
            "dm.request.accepted",
            json!({"request_id": A, "from": A, "to": A, "sealed_link": "AQI", "to_key": "AwQ"}),
        ),
        (
            "dm.request.closed",
            json!({"request_id": A, "reason": "expired"}),
        ),
        ("sync.resume_hint", json!({})),
        (
            "channel.activity",
            json!({"channels": [{"channel_id": A, "head_seq": 7}]}),
        ),
        (
            "expression.created",
            json!({"expression": expression(), "rev": "r1"}),
        ),
        (
            "expression.updated",
            json!({"expression": expression(), "rev": "r2"}),
        ),
        (
            "expression.deleted",
            json!({"expression_id": A, "kind": {"t": "emoji"}, "rev": "r3"}),
        ),
        (
            "automod.rules_updated",
            json!({"rule_id": A, "rule": {"rule_id": A, "name": "spam", "enabled": true,
                "trigger": {"t": "keyword", "keywords": ["free*"], "regex": [], "allow": []},
                "actions": [{"t": "block", "message": "no"}, {"t": "timeout", "duration_s": 60}],
                "exempt_roles": [], "exempt_channels": [], "creator_id": A,
                "created_at": 1, "updated_at": 2}}),
        ),
        (
            "automod.alert",
            json!({"rule_id": A, "rule_name": "spam", "trigger": "keyword", "member_id": A,
                "source": "message", "source_channel_id": A, "matched": "freebies",
                "actions": ["block", "alert"]}),
        ),
        (
            "safety.alert",
            json!({"kind": "raid", "count": 41, "window_s": 600, "until": 9,
                "suggestion": "lockdown"}),
        ),
        (
            "command.permissions_updated",
            json!({"bot_id": A, "command_id": null, "overrides": [
                {"kind": "channel", "id": "AAAAAAAAAAAAAAAAAAAAAA", "allow": false}
            ]}),
        ),
    ]
}

/// A custom emoji object (§8.16).
fn expression() -> Value {
    json!({"expression_id": A, "kind": {"t": "emoji"}, "name": "wave", "animated": false,
        "mime": "image/png", "sha3_256": "A".repeat(43), "size": 10, "width": 8, "height": 8,
        "created_at": 1})
}

#[test]
fn every_catalogue_event_decodes_with_unknown_fields() {
    let samples = samples();
    let names: BTreeSet<&str> = samples.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, Event::NAMES.iter().copied().collect());
    for (name, mut body) in samples {
        body["x_future"] = json!([1]);
        match Event::parse(name, &body.to_string()) {
            Ok(Parsed::Known(event)) => assert_eq!(event.name(), name),
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn unknown_and_reserved_types_are_ignorable() {
    for name in [
        "message.pinned",
        "voice.muted",
        "thread.created",
        "events",
        "",
    ] {
        assert_eq!(Event::parse(name, "{}").unwrap(), Parsed::Unknown, "{name}");
        assert_eq!(
            Event::parse(name, "not json").unwrap(),
            Parsed::Unknown,
            "{name}"
        );
    }
}

#[test]
fn malformed_known_events_are_errors() {
    assert!(
        matches!(Event::parse("message.deleted", "{}"), Err(BodyError::BadRequest { field: Some(f), .. }) if f == "message_id")
    );
    assert!(Event::parse("member.removed", r#"{"reason": "kicked"}"#).is_err());
    assert!(Event::parse("message.deleted", "[]").is_err());
    let ids = |n: usize| json!({"message_ids": vec![A; n]}).to_string();
    assert!(matches!(
        Event::parse("messages.bulk_deleted", &ids(1_000)),
        Ok(Parsed::Known(_))
    ));
    assert_eq!(
        Event::parse("messages.bulk_deleted", &ids(1_001)),
        Err(BodyError::PayloadTooLarge {
            field: "message_ids".into(),
            limit: 1_000
        })
    );
}

#[test]
fn streams_follow_the_catalogue() {
    let stream = |name: &str| {
        let body = samples().into_iter().find(|(n, _)| *n == name).unwrap().1;
        match Event::parse(name, &body.to_string()).unwrap() {
            Parsed::Known(e) => e.stream(),
            Parsed::Unknown => unreachable!(),
        }
    };
    assert_eq!(stream("message.created"), Stream::Channel);
    assert_eq!(stream("reaction.removed"), Stream::Channel);
    assert_eq!(stream("channel.created"), Stream::Member);
    assert_eq!(stream("membership.updated"), Stream::Member);
    assert_eq!(stream("member.joined"), Stream::Live);
    assert_eq!(stream("signal.typing"), Stream::Live);
    assert_eq!(stream("member.roles_updated"), Stream::Member);
    assert_eq!(Event::streams_of("nope"), None);
}

#[test]
fn channel_created_carries_the_visibility_reason() {
    let mut body = channel();
    body["reason"] = json!("access_gained");
    let Parsed::Known(Event::ChannelCreated(created)) =
        Event::parse("channel.created", &body.to_string()).unwrap()
    else {
        panic!("not channel.created");
    };
    assert_eq!(created.reason, Some(VisibilityReason::AccessGained));
    assert_eq!(created.channel.name, "general");
    let back = serde_json::to_value(&*created).unwrap();
    assert_eq!(back, body);
}
