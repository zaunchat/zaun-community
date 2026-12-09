//! `message.search` and bots (specification §8.5, §8.13, §8.15): a DM is searched by its two
//! participants only, the owner included in "everyone else", and a bot without
//! `message_content` finds only the messages it may read whole.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::search_kit;
use crate::support;

use bot_kit::{Files, connect_bot, dev_policy, install, manifest, net, package};
use search_kit::{call, find, post};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::ids::ChannelId;

const READ: u64 = 1 | 1 << 16 | 1 << 17;

/// Installs bot `app` with capabilities `caps` and connects it.
fn bot(net: &mut Net, files: &Files, f: &mut Fixture, app: &str, caps: Value) -> (Client, Value) {
    let pkg = package(app, "1.0.0", None, &manifest(app, "1.0.0", READ, caps));
    let card = ok(&install(
        net,
        files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    (connect_bot(net, &card, c), card)
}

#[test]
fn a_dm_is_searched_by_its_two_participants_only() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "dms", 2);
    let (mut bot, _) = bot(
        &mut net,
        &files,
        &mut f,
        "org.example.dm",
        json!({"dms": true}),
    );
    let m0 = f.members[0].member.unwrap();
    let dm = ok(&bot.call(&mut net, "dm.open", None, json!({"member_id": m0})));
    let dm: ChannelId = serde_json::from_value(dm["channel_id"].clone()).unwrap();
    post(&mut net, &mut bot, dm, "narwhal coupon for you");
    assert_eq!(find(&mut net, &mut f.members[0], "narwhal").1, 1);
    assert_eq!(find(&mut net, &mut bot, "narwhal").1, 1);
    // The owner and every other member: as if it did not exist.
    assert_eq!(find(&mut net, &mut f.owner, "narwhal").1, 0);
    assert_eq!(find(&mut net, &mut f.members[1], "narwhal").1, 0);
    let named = call(
        &mut net,
        &mut f.owner,
        json!({"content": "narwhal", "channel_ids": [dm]}),
    );
    assert_eq!(code(&named), "NOT_FOUND");
    // Closing it only hides it: its member still finds what is in it.
    ok(&f.members[0].call(&mut net, "dm.close", None, json!({"channel_id": dm})));
    assert_eq!(find(&mut net, &mut f.members[0], "narwhal").1, 1);
}

#[test]
fn a_bot_without_message_content_finds_only_what_concerns_it() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "content", 1);
    let g = f.general;
    let caps = json!({"dms": true});
    let (mut blind, card) = bot(&mut net, &files, &mut f, "org.example.blind", caps);
    let caps = json!({"message_content": true});
    let (mut reader, _) = bot(&mut net, &files, &mut f, "org.example.reader", caps);
    post(&mut net, &mut f.owner, g, "otter plans, secret");
    let mention = json!({ "everyone": false, "members": [card["member_id"]], "roles": [] });
    let body = json!({ "content": "hey bot, otter time", "mentions": mention });
    ok(&f.owner.call(&mut net, "message.send", Some(g), body));
    let own = post(&mut net, &mut blind, g, "otter report");
    let reply = json!({ "content": "thanks for the otter report", "reply_to": own });
    ok(&f.members[0].call(&mut net, "message.send", Some(g), reply));
    let m0 = f.members[0].member.unwrap();
    let dm = ok(&blind.call(&mut net, "dm.open", None, json!({"member_id": m0})));
    let dm: ChannelId = serde_json::from_value(dm["channel_id"].clone()).unwrap();
    post(&mut net, &mut f.members[0], dm, "an otter, privately");
    // What mentions it, what it wrote, replies to it and its DM; never the secret, which
    // would otherwise be confirmed by its mere count.
    let (mut hits, total) = find(&mut net, &mut blind, "otter");
    hits.sort();
    assert_eq!(total, 4, "{hits:?}");
    assert_eq!(
        hits,
        [
            "an otter, privately",
            "hey bot, otter time",
            "otter report",
            "thanks for the otter report"
        ]
    );
    // A bot holding `message_content` finds everything its permissions let it read.
    assert_eq!(find(&mut net, &mut reader, "otter").1, 4);
}

#[test]
fn author_type_tells_bots_from_people() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "kinds", 0);
    let g = f.general;
    let caps = json!({"message_content": true});
    let (mut bot, _) = bot(&mut net, &files, &mut f, "org.example.kinds", caps);
    post(&mut net, &mut bot, g, "beaver from a bot");
    post(&mut net, &mut f.owner, g, "beaver from a person");
    let by = |net: &mut Net, f: &mut Fixture, t: &str| {
        let body = json!({"content": "beaver", "author_type": t});
        search_kit::texts(&search_kit::search(net, &mut f.owner, body))
    };
    assert_eq!(by(&mut net, &mut f, "bot"), ["beaver from a bot"]);
    assert_eq!(by(&mut net, &mut f, "member"), ["beaver from a person"]);
}
