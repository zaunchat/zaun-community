//! Direct messages between a bot and a member (specification §8.15): only the two can see
//! them, the owner and administrators included; members control them; bots cannot spam.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use serde_json::{Value, json};
use support::{Client, Fixture, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MemberId};

type Net = support::Net;

const READ: u64 = 1 | 1 << 16 | 1 << 17;

fn with_bot(n: usize, dms: bool) -> (Net, Fixture, Client, Value) {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "dms", n);
    let caps = json!({"dms": dms});
    let pkg = package(
        "org.example.dm",
        "1.0.0",
        None,
        &manifest("org.example.dm", "1.0.0", READ, caps),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let bot = connect_bot(&mut net, &card, f.owner.community.unwrap());
    (net, f, bot, card)
}

fn channel(v: &Value) -> ChannelId {
    serde_json::from_value(v["channel_id"].clone()).unwrap()
}

fn reason(resp: &Value) -> &str {
    resp["error"]["reason"].as_str().unwrap_or_default()
}

#[test]
fn only_the_two_participants_see_a_dm() {
    let (mut net, mut f, mut bot, card) = with_bot(2, true);
    let m0 = f.members[0].member.unwrap();
    let dm = ok(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0})));
    assert_eq!(dm["kind"], json!({"t": "dm"}));
    let bot_member: MemberId = serde_json::from_value(card["member_id"].clone()).unwrap();
    let mut pair = vec![bot_member, m0];
    pair.sort_by_key(|m| *m.as_bytes());
    assert_eq!(
        dm["participants"],
        json!(pair),
        "both participants, sorted by id bytes"
    );
    let ch = channel(&dm);
    let again = ok(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0})));
    assert_eq!(channel(&again), ch, "one DM per pair");
    ok(&bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "hello there"}),
    ));
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(m.events_of("dm.created").len(), 1);
    assert!(
        m.events_of("message.created")
            .iter()
            .any(|e| e["body"]["content"] == "hello there")
    );
    let listed = ok(&m.call(&mut net, "dm.list", None, json!({})));
    assert_eq!(listed["channels"].as_array().unwrap().len(), 1);
    let snap = ok(&m.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({"part": "channels", "limit": 100}),
    ));
    assert!(snap.to_string().contains(&ch.to_b64()));
    // The owner holds every permission, yet cannot see, read or write it.
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("dm.created").is_empty());
    let history = f
        .owner
        .call(&mut net, "message.history", Some(ch), json!({"limit": 10}));
    assert_eq!(code(&history), "NOT_FOUND");
    let snap = ok(&f.owner.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({"part": "channels", "limit": 100}),
    ));
    assert!(!snap.to_string().contains(&ch.to_b64()));
    // Nor can an administrator.
    let role = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "admin", "permissions": P::ADMINISTRATOR.bits().to_string()}),
    ));
    let other = f.members[1].member.unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": other, "add": [role["role_id"]], "remove": []}),
    ));
    let admin = &mut f.members[1];
    assert_eq!(
        code(&admin.call(&mut net, "message.history", Some(ch), json!({"limit": 10}))),
        "NOT_FOUND"
    );
    assert_eq!(
        code(&admin.call(&mut net, "message.send", Some(ch), json!({"content": "x"}))),
        "NOT_FOUND"
    );
    assert_eq!(
        code(&admin.call(&mut net, "channel.delete", Some(ch), json!({}))),
        "NOT_FOUND"
    );
}

#[test]
fn members_control_dms() {
    let (mut net, mut f, mut bot, _) = with_bot(2, true);
    let (m0, m1) = (f.members[0].member.unwrap(), f.members[1].member.unwrap());
    ok(&f.members[1].call(
        &mut net,
        "member.settings.update",
        None,
        json!({"dms_from_bots": false}),
    ));
    let got = ok(&f.members[1].call(&mut net, "member.settings.get", None, json!({})));
    assert_eq!(got["dms_from_bots"], false);
    let refused = bot.call(&mut net, "dm.open", None, json!({"member_id": m1}));
    assert_eq!(
        (code(&refused).as_str(), reason(&refused)),
        ("FORBIDDEN", "dms_closed")
    );
    let ch = channel(&ok(&bot.call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": m0}),
    )));
    let m = &mut f.members[0];
    ok(&m.call(&mut net, "dm.close", None, json!({"channel_id": ch})));
    m.pull(&mut net);
    assert_eq!(m.events_of("dm.closed").len(), 1);
    assert!(
        ok(&m.call(&mut net, "dm.list", None, json!({})))["channels"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let blocked = bot.call(&mut net, "message.send", Some(ch), json!({"content": "hi"}));
    assert_eq!(reason(&blocked), "dms_closed");
    assert_eq!(
        reason(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0}))),
        "dms_closed"
    );
    // Writing reopens it for the member, and the bot may answer.
    ok(&m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "back"}),
    ));
    ok(&bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "welcome back"}),
    ));
    // A DM is between one bot and one person.
    let between = f.members[0].call(&mut net, "dm.open", None, json!({"member_id": m1}));
    assert_eq!(code(&between), "BAD_REQUEST");
}

#[test]
fn bots_cannot_spam() {
    let (mut net, mut f, mut bot, _) = with_bot(1, true);
    let m0 = f.members[0].member.unwrap();
    let ch = channel(&ok(&bot.call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": m0}),
    )));
    for i in 0..5 {
        ok(&bot.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({"content": format!("ad {i}")}),
        ));
    }
    let limited = bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "more"}),
    );
    assert_eq!(code(&limited), "RATE_LIMITED");
    assert_eq!(limited["error"]["category"], "dms");
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "stop"}),
    ));
    ok(&bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "sorry"}),
    ));
}

#[test]
fn a_bot_without_the_dms_capability_neither_opens_nor_takes_dms() {
    let (mut net, mut f, mut bot, card) = with_bot(1, false);
    let m0 = f.members[0].member.unwrap();
    assert_eq!(
        code(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0}))),
        "FORBIDDEN"
    );
    let to_bot = f.members[0].call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": card["member_id"]}),
    );
    assert_eq!(reason(&to_bot), "dms_closed");
}

#[test]
fn a_member_may_open_a_dm_with_a_bot() {
    let (mut net, mut f, mut bot, card) = with_bot(1, true);
    let dm = ok(&f.members[0].call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": card["member_id"]}),
    ));
    let ch = channel(&dm);
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "help"}),
    ));
    bot.pull(&mut net);
    assert_eq!(bot.events_of("dm.created").len(), 1);
    let created = bot.events_of("message.created");
    assert!(
        created.iter().any(|e| e["body"]["content"] == "help"),
        "a DM to a bot is always whole"
    );
}

/// A bot that lost the `dms` capability cannot write into the DMs it opened (audit L2).
#[test]
fn a_bot_without_dms_cannot_write_into_an_open_dm() {
    let (mut net, mut f, mut bot, card) = with_bot(1, true);
    let m0 = f.members[0].member.unwrap();
    let dm = ok(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0})));
    let ch = channel(&dm);
    ok(&bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "hello"}),
    ));
    ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "capabilities": {}}),
    ));
    let refused = bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "again"}),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    // The member still writes, and the bot still answers interactions there (they asked).
    ok(&f.members[0].call(&mut net, "message.send", Some(ch), json!({"content": "hi"})));
}
