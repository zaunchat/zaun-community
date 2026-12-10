//! A hosted bot's presence (specification §10.5, ADR-0019): online while its local connection
//! is open (from load, idle or not, across host restarts), offline when it closes, and it may
//! set its own status, activity and custom status.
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

/// The members `presence.list` shows online.
fn online(net: &mut support::Net, who: &mut support::Client) -> Vec<serde_json::Value> {
    let listed = ok(&who.call(net, "presence.list", None, json!({})));
    listed["presences"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["status"]["t"] == "online")
        .map(|p| p["member_id"].clone())
        .collect()
}

/// Opens each bot's local connection and says hello, as the host's runtime does when it
/// loads the bots (at install, and for every running bot at startup).
fn load_all(
    net: &mut support::Net,
    cards: &[serde_json::Value],
    c: zaun_community_protocol::ids::CommunityId,
) -> Vec<support::Client> {
    cards.iter().map(|card| connect_bot(net, card, c)).collect()
}

#[test]
fn every_running_bot_is_online_idle_or_not_across_restarts_until_it_stops() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "pidle", 0);
    let ch = f.general;
    let mut cards = Vec::new();
    for app in ["org.example.count", "org.example.mod", "org.example.quran"] {
        let pkg = package(app, "1.0.0", None, &manifest(app, "1.0.0", SEND, json!({})));
        cards.push(ok(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &pkg,
            json!({}),
        )));
    }
    let c = f.owner.community.unwrap();
    let ids: Vec<serde_json::Value> = cards.iter().map(|k| k["member_id"].clone()).collect();
    let mut bots = load_all(&mut net, &cards, c);
    // One bot sets its own activity; the others never send a thing.
    net.advance(3_001);
    signal(
        &mut net,
        &mut bots[0],
        "signal.presence",
        None,
        json!({
            "status": { "t": "dnd" },
            "activity": { "type": "watching", "name": "the count" }
        }),
    );
    net.advance(3_001);
    let shown = |net: &mut support::Net, who: &mut support::Client| {
        let listed = ok(&who.call(net, "presence.list", None, json!({})));
        listed["presences"].as_array().unwrap().clone()
    };
    let list = shown(&mut net, &mut f.owner);
    assert_eq!(list.len(), 3, "{list:?}");
    let first = list.iter().find(|p| p["member_id"] == ids[0]).unwrap();
    assert_eq!(first["status"]["t"], "dnd");
    assert_eq!(first["activity"]["name"], "the count");
    assert_eq!(online(&mut net, &mut f.owner).len(), 2);

    // Idle for hours: still online, and a member who connects later sees them all.
    for _ in 0..120 {
        net.advance(60_000);
    }
    f.owner.hello(&mut net, Some(c));
    let list = shown(&mut net, &mut f.owner);
    assert_eq!(list.len(), 3, "idle bots stay online: {list:?}");

    // The host restarts: the bots' connections are restored from the database, then the
    // runtime loads every running bot again. Each is online from load, without activity.
    net.restart();
    let _bots = load_all(&mut net, &cards, c);
    f.owner.hello(&mut net, Some(c));
    let mut after = online(&mut net, &mut f.owner);
    after.sort_by_key(ToString::to_string);
    let mut want = ids.clone();
    want.sort_by_key(ToString::to_string);
    assert_eq!(after, want, "every running bot is online after a restart");
    for _ in 0..30 {
        net.advance(60_000);
    }
    assert_eq!(online(&mut net, &mut f.owner).len(), 3);

    // Disabled: the engine closes its connection, the runtime stops it, it goes offline.
    let disabled = ok(&f.owner.call(
        &mut net,
        "bot.disable",
        None,
        json!({"bot_id": cards[1]["bot_id"]}),
    ));
    assert_eq!(disabled["bot_id"], cards[1]["bot_id"]);
    net.feed(Inbound::Closed(bot_kit::bot_tref(&cards[1])));
    // Removed: the same.
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": cards[2]["bot_id"]}),
    ));
    net.feed(Inbound::Closed(bot_kit::bot_tref(&cards[2])));
    net.advance(3_001);
    assert_eq!(online(&mut net, &mut f.owner), [ids[0].clone()]);
    // Crashed (the runtime stops it): offline too.
    net.feed(Inbound::Closed(bot_kit::bot_tref(&cards[0])));
    net.advance(3_001);
    assert!(online(&mut net, &mut f.owner).is_empty());

    // A disabled bot stays offline over a restart: the runtime does not load it.
    net.restart();
    f.owner.hello(&mut net, Some(c));
    net.advance(3_001);
    assert!(online(&mut net, &mut f.owner).is_empty());
}
