//! A hosted bot's presence (specification §10.5, ADR-0019): online while its local connection
//! is open, offline when it closes, and it may set its own status, activity and custom status.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::membership_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use membership_kit::signal;
use serde_json::json;
use support::{community, ok};
use zaun_community_engine::transport::Inbound;

const SEND: u64 = 1 << 16 | 1;

#[test]
fn a_hosted_bot_is_online_while_connected_and_sets_its_activity() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "pbots", 1);
    let ch = f.general;
    let pkg = package(
        "org.example.dj",
        "1.0.0",
        None,
        &manifest("org.example.dj", "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    let mut bot = connect_bot(&mut net, &card, c);
    f.owner.pull(&mut net);
    let online = f.owner.events_of("signal.presence");
    assert_eq!(
        online.last().unwrap()["body"]["presences"][0]["member_id"],
        card["member_id"]
    );
    assert_eq!(
        online.last().unwrap()["body"]["presences"][0]["status"]["t"],
        "online"
    );

    // The bot names what it plays, and sets a custom status.
    net.advance(3_001);
    signal(
        &mut net,
        &mut bot,
        "signal.presence",
        None,
        json!({
            "status": { "t": "online" },
            "activity": { "type": "listening", "name": "lofi radio" }
        }),
    );
    let status = ok(&bot.call(
        &mut net,
        "member.status.set",
        None,
        json!({ "text": "Type /play" }),
    ));
    assert_eq!(status["status_text"], "Type /play");
    f.owner.pull(&mut net);
    let last = f
        .owner
        .events_of("signal.presence")
        .last()
        .cloned()
        .unwrap();
    assert_eq!(
        last["body"]["presences"][0]["activity"]["name"],
        "lofi radio"
    );
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert!(
        listed["presences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["member_id"] == card["member_id"])
    );

    // Stopping the bot closes its connection: offline.
    net.feed(Inbound::Closed(bot.tref.clone()));
    // Held one window, in case it comes back (§10.5).
    net.advance(3_000);
    f.owner.pull(&mut net);
    let gone = f
        .owner
        .events_of("signal.presence")
        .last()
        .cloned()
        .unwrap();
    assert_eq!(gone["body"]["presences"][0]["status"]["t"], "offline");
}
