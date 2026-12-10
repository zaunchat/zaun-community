//! `message.get` (specification §8.5): one message as `message.history` would show it, a
//! hidden, deleted, foreign or floored message `NOT_FOUND`, and a bot without
//! `message_content` reading it stripped unless it concerns the bot.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::bot_kit;
use crate::support;

use admin_common::channel;
use bot_kit::{Files, connect_bot, dev_policy, install, manifest, net, package};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MessageId, RoleId};

const READ: u64 = 1 | 1 << 16 | 1 << 17;

fn send(net: &mut Net, by: &mut Client, ch: ChannelId, body: Value) -> MessageId {
    net.clock.advance(1_000);
    let sent = ok(&by.call(net, "message.send", Some(ch), body));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn get(net: &mut Net, by: &mut Client, ch: ChannelId, m: MessageId) -> Value {
    by.call(net, "message.get", Some(ch), json!({ "message_id": m }))
}

/// A text channel whose `@everyone` override denies `deny`.
fn denying(net: &mut Net, owner: &mut Client, name: &str, deny: P) -> ChannelId {
    let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
        "allow": "0", "deny": deny.bits().to_string() }]);
    channel(
        net,
        owner,
        json!({ "kind": { "t": "text" }, "name": name, "overrides": overrides }),
    )
}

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
fn a_member_gets_a_message_as_history_shows_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Get", 1);
    let ch = f.general;
    let m = send(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "content": "hello there" }),
    );
    let reader = &mut f.members[0];
    let got = ok(&get(&mut net, reader, ch, m));
    assert_eq!(got["message_id"], json!(m));
    assert_eq!(got["content"], "hello there");
    assert_eq!(got["author_id"], json!(f.owner.member.unwrap()));
    // The same object message.history holds.
    let page = ok(&reader.call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    assert_eq!(page["messages"][0], got);
}

#[test]
fn a_deleted_foreign_or_hidden_message_is_not_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Gone", 1);
    let ch = f.general;
    let gone = send(&mut net, &mut f.owner, ch, json!({ "content": "gone" }));
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({ "message_id": gone }),
    ));
    assert_eq!(
        code(&get(&mut net, &mut f.members[0], ch, gone)),
        "NOT_FOUND"
    );
    // A message of another channel is not one of this channel's.
    let other = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "other" }),
    );
    let there = send(&mut net, &mut f.owner, other, json!({ "content": "there" }));
    assert_eq!(
        code(&get(&mut net, &mut f.members[0], ch, there)),
        "NOT_FOUND"
    );
    ok(&get(&mut net, &mut f.members[0], other, there));
    // A channel the member cannot view: NOT_FOUND; one it views without history: FORBIDDEN.
    let hidden = denying(&mut net, &mut f.owner, "hidden", P::VIEW_CHANNEL);
    let secret = send(
        &mut net,
        &mut f.owner,
        hidden,
        json!({ "content": "secret" }),
    );
    assert_eq!(
        code(&get(&mut net, &mut f.members[0], hidden, secret)),
        "NOT_FOUND"
    );
    let blind = denying(&mut net, &mut f.owner, "blind", P::READ_MESSAGE_HISTORY);
    let old = send(&mut net, &mut f.owner, blind, json!({ "content": "old" }));
    assert_eq!(
        code(&get(&mut net, &mut f.members[0], blind, old)),
        "FORBIDDEN"
    );
    // The owner reads both.
    ok(&get(&mut net, &mut f.owner, hidden, secret));
    // No channel at all: BAD_REQUEST{channel_id}.
    let none = f
        .owner
        .call(&mut net, "message.get", None, json!({ "message_id": old }));
    assert_eq!(code(&none), "BAD_REQUEST");
}

#[test]
fn a_bot_without_message_content_gets_it_stripped_unless_it_concerns_the_bot() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "Bots", 0);
    let ch = f.general;
    let (mut blind, card) = bot(&mut net, &files, &mut f, "org.example.blind", json!({}));
    let caps = json!({ "message_content": true });
    let (mut reader, _) = bot(&mut net, &files, &mut f, "org.example.reader", caps);
    let plain = send(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "content": "secret plans" }),
    );
    let mentions = json!({ "everyone": false, "members": [card["member_id"]], "roles": [] });
    let named = send(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "content": "hey bot", "mentions": mentions }),
    );
    let stripped = ok(&get(&mut net, &mut blind, ch, plain));
    assert_eq!(stripped["content"], "");
    assert_eq!(stripped["message_id"], json!(plain));
    assert_eq!(
        ok(&get(&mut net, &mut blind, ch, named))["content"],
        "hey bot"
    );
    // A reply to the bot's own message reaches it whole, as does its own message.
    let own = send(&mut net, &mut blind, ch, json!({ "content": "bot says" }));
    assert_eq!(
        ok(&get(&mut net, &mut blind, ch, own))["content"],
        "bot says"
    );
    let reply = send(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "content": "replying", "reply_to": own }),
    );
    assert_eq!(
        ok(&get(&mut net, &mut blind, ch, reply))["content"],
        "replying"
    );
    // With message_content: whole.
    assert_eq!(
        ok(&get(&mut net, &mut reader, ch, plain))["content"],
        "secret plans"
    );
}
