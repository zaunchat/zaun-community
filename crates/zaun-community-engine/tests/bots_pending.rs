//! A bot whose update waits in `pending_approval` keeps serving its current version
//! (specification §8.13): its commands stay listed, interactions reach it, and it keeps
//! taking DMs. Only the owner's decision changes what runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, install, manifest, net, package, upload};
use serde_json::json;
use support::{community, ok};
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_protocol::crypto::SecretKey;

const READ: u64 = 1 | 1 << 16 | 1 << 17;

/// A manifest asking for `caps` and for typing events.
fn typing_manifest(app: &str, version: &str, caps: serde_json::Value) -> Vec<u8> {
    let mut m: serde_json::Value =
        serde_json::from_slice(&manifest(app, version, READ, caps)).unwrap();
    m["events"] = json!(["signal.typing"]);
    serde_json::to_vec(&m).unwrap()
}

#[test]
fn a_bot_waiting_for_approval_keeps_serving_its_current_version() {
    let (mut net, files) = net(BotPolicy::default());
    let mut f = community(&mut net, "pending", 1);
    let ch = f.general;
    let key = SecretKey::generate().unwrap();
    let app = "org.example.ping";
    let caps = json!({"dms": true});
    let v1 = package(
        app,
        "1.0.0",
        Some(&key),
        &typing_manifest(app, "1.0.0", caps),
    );
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    let c = f.owner.community.unwrap();
    let mut bot = connect_bot(&mut net, &card, c);
    let set = ok(&bot.call(
        &mut net,
        "command.set",
        Some(ch),
        json!({"commands": [{"name": "ping", "description": "Ping"}]}),
    ));
    let command = set["commands"][0]["command_id"].clone();

    let wider = json!({"dms": true, "message_content": true});
    let v2 = package(
        app,
        "2.0.0",
        Some(&key),
        &typing_manifest(app, "2.0.0", wider),
    );
    let id = upload(&mut net, &files, &mut f.owner, ch, &v2);
    let pending = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(pending["state"], "pending_approval");
    assert_eq!(pending["version"], "1.0.0");

    let list = ok(&f.members[0].call(&mut net, "command.list", Some(ch), json!({})));
    assert_eq!(
        list["commands"][0]["command_id"], command,
        "/ping stays listed"
    );
    let body = json!({"type": 2, "data": {"command_id": command, "options": []}});
    ok(&f.members[0].call(&mut net, "interaction.create", Some(ch), body));
    bot.pull(&mut net);
    assert!(
        !bot.events_of("interaction.created").is_empty(),
        "the interaction reaches the running version"
    );
    // Typing in the channel reaches it: it still gets the events it asked for.
    let typing = json!({"v": 1, "type": "signal.typing", "request_id": null,
        "community_id": c, "channel_id": ch, "body": {}});
    f.members[0].send_text(&mut net, &typing.to_string());
    net.advance(5_000);
    bot.pull(&mut net);
    assert!(
        !bot.events_of("signal.typing").is_empty(),
        "typing events reach the running version"
    );
    let m0 = f.members[0].member.unwrap();
    ok(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0})));
}
