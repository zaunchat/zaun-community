//! End to end: a channel manager built against zaun:bot@1.0.0
//! (`zaun-bot-runtime/tests/guests/channels`, driven by the owner's messages) through the
//! engine, the bridge and the runtime. With `MANAGE_CHANNELS` and `MANAGE_ROLES` it creates a
//! private channel (`@everyone` denied, itself allowed), gives a member below it access and is
//! refused for a member above it, reads the overrides back, renames, locks and deletes the
//! channel. Building the guest needs `wasm32-wasip2`, so this runs only with
//! `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::bits::Permissions as P;

use super::bot_e2e_moderation_tests::{ask, basic, id, install, line};
use super::bot_e2e_tests::{Host, enabled, guest, package_with};

/// A plain 0.1.0 bot as `app`, a member to give overrides to.
fn other(app: &str) -> Vec<u8> {
    let manifest = json!({"app_id": app, "version": "1.0.0", "name": "Other",
        "permissions": basic().bits().to_string()});
    package_with(&guest("echo"), "0.1.0", &manifest)
}

/// What the channel manager asks for.
fn manager() -> P {
    basic() | P::MANAGE_CHANNELS | P::MANAGE_ROLES
}

#[test]
fn a_1_0_0_bot_creates_a_private_channel_and_manages_its_overrides() {
    if !enabled() {
        return;
    }
    let mut h = Host::start(false);
    // Two other members: one below the manager's role, one above it.
    let below = install(&h, other("org.zaun.below"), 1, None);
    let manifest = json!({"app_id": "org.zaun.channels", "version": "1.0.0", "name": "Channels",
        "permissions": manager().bits().to_string(), "events": ["*"],
        "capabilities": {"message_content": true}});
    let package = package_with(&guest("channels"), "1.0.0", &manifest);
    let card = install(&h, package, 2, Some(manager()));
    let above = install(&h, other("org.zaun.above"), 3, None);
    let (bot, me) = (id(&card, "bot_id"), id(&card, "member_id"));
    let (below, above) = (id(&below, "member_id"), id(&above, "member_id"));
    line(&h, &bot, &format!("ready {me}"), 0);

    let created = ask(&mut h, &bot, &me, "create ticket-0001", 0);
    let channel = created
        .strip_prefix("create ok ")
        .and_then(|r| r.strip_suffix(" ticket-0001"))
        .unwrap_or_else(|| panic!("{created}"))
        .to_owned();
    let event = h
        .owner
        .event(|e| e["type"] == "channel.created" && e["body"]["channel_id"] == channel.as_str());
    let overrides = &event["body"]["overrides"];
    assert_eq!(overrides.as_array().unwrap().len(), 2, "{event}");

    // A member below the bot may be let in; one above it may not (permissions §4.4).
    let allowed = ask(&mut h, &bot, &me, &format!("allow {channel} {below}"), 0);
    assert_eq!(allowed, "allow ok");
    let refused = ask(&mut h, &bot, &me, &format!("allow {channel} {above}"), 1);
    assert!(refused.starts_with("allow FORBIDDEN"), "{refused}");
    let read = ask(&mut h, &bot, &me, &format!("overrides {channel}"), 0);
    assert!(read.contains("r:AAAAAAAAAAAAAAAAAAAAAA:0:1"), "{read}");
    assert!(read.contains(&format!("m:{me}:65537:0")), "{read}");
    assert!(read.contains(&format!("m:{below}:65537:0")), "{read}");
    assert_eq!(
        ask(&mut h, &bot, &me, &format!("forget {channel} {below}"), 0),
        "forget ok"
    );

    assert_eq!(
        ask(
            &mut h,
            &bot,
            &me,
            &format!("rename {channel} closed-0001"),
            0
        ),
        "rename ok closed-0001"
    );
    assert_eq!(
        ask(&mut h, &bot, &me, &format!("lock {channel}"), 0),
        format!("lock ok {channel}")
    );
    assert_eq!(
        ask(&mut h, &bot, &me, &format!("delete {channel}"), 0),
        "delete ok"
    );
    h.owner
        .event(|e| e["type"] == "channel.deleted" && e["body"]["channel_id"] == channel.as_str());
    h.stop();
}
