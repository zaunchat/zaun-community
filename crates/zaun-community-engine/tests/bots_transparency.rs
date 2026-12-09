//! What members see of bots (specification §8.13): the bot card for everyone, announcements
//! of every change, the BOT flag, and the message-content capability.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use serde_json::json;
use support::{community, ok};
use zaun_community_engine::bot_policy::BotEffect;
use zaun_community_engine::transport::Control;

const READ: u64 = 1 | 1 << 16 | 1 << 17;

#[test]
fn every_member_reads_the_card_and_hears_every_change() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 1);
    let ch = f.general;
    let caps = json!({"message_content": true, "network": ["api.example.org"]});
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", READ, caps),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({"grants": {"capabilities": {"message_content": true}}}),
    ));
    let m = &mut f.members[0];
    m.pull(&mut net);
    let updated = m.events_of("bot.updated");
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0]["body"]["capabilities"]["message_content"], true);
    let seen = ok(&m.call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert_eq!(seen["permissions"], READ.to_string());
    assert_eq!(seen["capabilities"]["network"], json!([]));
    assert!(
        seen.get("requested").is_none(),
        "members see requests only while one waits"
    );
    let owner_view =
        ok(&f
            .owner
            .call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert_eq!(
        owner_view["requested"]["capabilities"]["network"],
        json!(["api.example.org"])
    );
    let list = ok(&m.call(&mut net, "bot.list", None, json!({})));
    assert_eq!(list["bots"].as_array().unwrap().len(), 1);
    let member = ok(&m.call(
        &mut net,
        "member.get",
        None,
        json!({"member_id": card["member_id"]}),
    ));
    assert_eq!(member["bot_id"], card["bot_id"]);
    ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "capabilities": {}}),
    ));
    m.pull(&mut net);
    let again = m.events_of("bot.updated");
    assert_eq!(
        again.last().unwrap()["body"]["capabilities"]["message_content"],
        false
    );
}

#[test]
fn without_message_content_a_bot_sees_only_what_concerns_it() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 0);
    let ch = f.general;
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", READ, json!({})),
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
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "secret plans"}),
    ));
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "hey bot",
        "mentions": {"everyone": false, "members": [card["member_id"]], "roles": []}}),
    ));
    bot.pull(&mut net);
    let created = bot.events_of("message.created");
    let contents: Vec<&str> = created
        .iter()
        .map(|e| e["body"]["content"].as_str().unwrap())
        .collect();
    assert_eq!(contents, vec!["", "hey bot"]);
    let page = ok(&bot.call(&mut net, "message.history", Some(ch), json!({"limit": 10})));
    let history: Vec<&str> = page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert!(!history.contains(&"secret plans"));
}

#[test]
fn a_kicked_bot_is_disabled_and_stopped() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 0);
    let ch = f.general;
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", READ, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    net.transport.controls.clear();
    ok(&f.owner.call(
        &mut net,
        "member.kick",
        None,
        json!({"member_id": card["member_id"]}),
    ));
    assert!(
        net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::Bot(BotEffect::Unload { .. })))
    );
    let after = ok(&f
        .owner
        .call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert_eq!(after["state"], "disabled");
}
