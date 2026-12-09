//! A bot without `message_content` gets messages that mention it whole (specification
//! §8.13): in `message.history`, and in the `message.updated` of an edit, as well as live.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use serde_json::{Value, json};
use support::{community, ok};

const READ: u64 = 1 | 1 << 16 | 1 << 17;

fn contents(list: &[Value], at: &str) -> Vec<String> {
    list.iter()
        .map(|v| v.pointer(at).and_then(Value::as_str).unwrap().to_owned())
        .collect()
}

#[test]
fn a_mentioned_bot_reads_the_message_in_history_and_its_edits() {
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
    let send = |body: Value, f: &mut support::Fixture, net: &mut support::Net| {
        ok(&f.owner.call(net, "message.send", Some(ch), body))["message_id"].clone()
    };
    let secret = send(json!({ "content": "secret plans" }), &mut f, &mut net);
    let mentions = json!({ "everyone": false, "members": [card["member_id"]], "roles": [] });
    let hey = send(
        json!({ "content": "hey bot", "mentions": mentions }),
        &mut f,
        &mut net,
    );

    let page = ok(&bot.call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    let mut history = contents(page["messages"].as_array().unwrap(), "/content");
    history.sort();
    assert_eq!(history, vec!["", "hey bot"]);

    for (id, text) in [(&secret, "secret edited"), (&hey, "hey bot, edited")] {
        let body = json!({ "message_id": id, "content": text });
        ok(&f.owner.call(&mut net, "message.edit", Some(ch), body));
    }
    bot.pull(&mut net);
    let updated = bot.events_of("message.updated");
    assert_eq!(
        contents(&updated, "/body/content"),
        vec!["", "hey bot, edited"]
    );
}
