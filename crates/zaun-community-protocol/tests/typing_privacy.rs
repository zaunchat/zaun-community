//! The channel `typing` setting and the two `signal.typing` shapes (specification §8.2, §10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::event::{Event, Parsed};
use zaun_community_protocol::model::TypingMode;

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

#[test]
fn channel_update_takes_a_typing_mode_and_never_null() {
    let ok = Command::parse(
        "channel.update",
        &json!({ "typing": "anonymous" }).to_string(),
    );
    match ok.unwrap() {
        Command::ChannelUpdate(u) => {
            assert_eq!(
                u.typing,
                zaun_community_protocol::json::Patch::Set(TypingMode::Anonymous)
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(Command::parse("channel.update", &json!({ "typing": null }).to_string()).is_err());
    assert!(Command::parse("channel.update", &json!({ "typing": "hidden" }).to_string()).is_err());
    let create = json!({ "kind": { "t": "text" }, "name": "quiet", "typing": "off" });
    assert!(Command::parse("channel.create", &create.to_string()).is_ok());
}

#[test]
fn typing_events_name_members_or_count_them() {
    let parse = |body: serde_json::Value| match Event::parse("signal.typing", &body.to_string()) {
        Ok(Parsed::Known(Event::SignalTyping(t))) => t,
        other => panic!("{other:?}"),
    };
    let named = parse(json!({ "channel_id": A, "member_ids": [A] }));
    assert_eq!(named.member_ids.len(), 1);
    assert_eq!(named.count, None);
    let anonymous = parse(json!({ "channel_id": A, "count": 3, "typing_seq": 7 }));
    assert!(anonymous.member_ids.is_empty());
    assert_eq!((anonymous.count, anonymous.typing_seq), (Some(3), 7));
    let written = serde_json::to_value(&anonymous).unwrap();
    assert_eq!(
        written,
        json!({ "channel_id": A, "count": 3, "typing_seq": 7 }),
        "no member_ids key"
    );
    // A stop: `stopped`, written only when set.
    let stop = Command::parse("signal.typing", &json!({ "stopped": true }).to_string()).unwrap();
    assert!(matches!(stop, Command::SignalTyping(t) if t.stopped));
    let start = zaun_community_protocol::command::signal::Typing::default();
    assert_eq!(serde_json::to_value(start).unwrap(), json!({}));
}

#[test]
fn a_channel_without_the_field_is_named() {
    let channel: zaun_community_protocol::command::object::Channel =
        serde_json::from_value(json!({
            "channel_id": A, "kind": { "t": "text" }, "name": "general", "topic": null,
            "parent_id": null, "position": 0, "slowmode_s": 0, "locked": false,
            "retention": { "max_age_s": null, "max_count": null }, "sync_with_parent": true,
            "history": { "t": "full" }, "history_rev": 1, "distribution": { "t": "direct_simplex" },
            "overrides": [], "config": {}
        }))
        .unwrap();
    assert_eq!(channel.typing, TypingMode::Named);
    assert!(
        serde_json::to_value(&channel)
            .unwrap()
            .get("typing")
            .is_none()
    );
    let quiet = zaun_community_protocol::command::object::Channel {
        typing: TypingMode::Off,
        ..channel
    };
    assert_eq!(serde_json::to_value(&quiet).unwrap()["typing"], "off");
}
