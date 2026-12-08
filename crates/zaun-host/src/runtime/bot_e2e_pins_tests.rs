//! End to end: a pinning bot built against zaun:bot@0.6.0
//! (`zaun-bot-runtime/tests/guests/echo6`, driven by the owner's messages) through the engine,
//! the bridge and the runtime. Its pin is refused until the operator grants `PIN_MESSAGES`;
//! then it pins two messages (the owner hears `channel.pins_updated` and the host's notice,
//! posted for the bot), lists them newest first a page at a time, and unpins one.
//! Building the guest needs `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::{Capabilities, Grants};

use super::bot_e2e_moderation_tests::{ask, basic, id, install, line, say};
use super::bot_e2e_tests::{Host, enabled, guest, package_with};

/// What the pinner asks for.
fn pinner() -> P {
    basic() | P::PIN_MESSAGES
}

#[test]
fn a_0_6_0_bot_pins_lists_and_unpins_messages() {
    if !enabled() {
        return;
    }
    let mut h = Host::start(false);
    let manifest = json!({"app_id": "org.zaun.pinner", "version": "1.0.0", "name": "Pinner",
        "permissions": pinner().bits().to_string(), "events": ["*"],
        "capabilities": {"message_content": true}});
    let package = package_with(&guest("echo6"), "0.6.0", &manifest);
    let card = install(&h, package, 1, Some(basic()));
    let (bot, me) = (id(&card, "bot_id"), id(&card, "member_id"));
    line(&h, &bot, &format!("ready {me}"), 0);
    let first = say(&mut h, "pin this").as_str().unwrap().to_owned();

    // Not granted: the engine refuses the pin like any member's.
    let refused = ask(&mut h, &bot, &me, &format!("pin {first}"), 0);
    assert!(refused.starts_with("pin FORBIDDEN"), "{refused}");
    h.operator(OperatorBotOp::Grant {
        bot: serde_json::from_value(card["bot_id"].clone()).unwrap(),
        grants: Grants {
            permissions: pinner(),
            capabilities: Capabilities {
                message_content: true,
                ..Capabilities::default()
            },
        },
    });
    let mut pins = 1;
    while ask(&mut h, &bot, &me, &format!("pin {first}"), pins) != "pin ok" {
        pins += 1;
        assert!(pins < 5, "{:?}", h.logs_of(&bot));
    }
    let updated = h.owner.event(|e| {
        e["type"] == "channel.pins_updated" && e["body"]["message_id"] == first.as_str()
    });
    assert_eq!(updated["body"]["pinned"], true);
    assert_eq!(updated["body"]["pinned_by"], me.as_str());
    // The host's notice, posted for the bot, names the pinned message.
    let notice = h
        .owner
        .event(|e| e["type"] == "message.created" && e["body"]["kind"] == "pin");
    assert_eq!(notice["body"]["author_id"], me.as_str());
    assert_eq!(notice["body"]["reference"], first.as_str());

    // A second pin; the list is newest first, read a page of one at a time.
    let second = say(&mut h, "and this").as_str().unwrap().to_owned();
    pins += 1;
    assert_eq!(
        ask(&mut h, &bot, &me, &format!("pin {second}"), pins),
        "pin ok"
    );
    let listed = ask(&mut h, &bot, &me, "pins", 0);
    let ids: Vec<&str> = listed
        .strip_prefix("pins ok ")
        .unwrap()
        .split(',')
        .map(|p| p.split('@').next().unwrap())
        .collect();
    assert_eq!(ids, [second.as_str(), first.as_str()], "{listed}");
    assert!(listed.contains(&format!(":{me}")), "{listed}");

    // Unpinning tells the channel and leaves one pin.
    assert_eq!(
        ask(&mut h, &bot, &me, &format!("unpin {first}"), 0),
        "unpin ok"
    );
    h.owner.event(|e| {
        e["type"] == "channel.pins_updated"
            && e["body"]["message_id"] == first.as_str()
            && e["body"]["pinned"] == false
    });
    let listed = ask(&mut h, &bot, &me, "pins", 1);
    assert!(
        listed.starts_with(&format!("pins ok {second}@")) && !listed.contains(','),
        "{listed}"
    );
    h.stop();
}
