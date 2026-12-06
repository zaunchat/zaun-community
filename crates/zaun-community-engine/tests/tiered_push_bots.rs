//! Bots get every channel event in full whatever they view (specification §10.5): they keep
//! state from what they are pushed and never get `channel.activity`. (One without
//! `message_content` gets them stripped, as always.)
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod bot_kit;
mod membership_kit;
mod support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use membership_kit::signal;
use serde_json::json;
use support::{community, ok};

/// `VIEW_CHANNEL`, `SEND_MESSAGES`, `READ_MESSAGE_HISTORY`.
const READ: u64 = 1 | 1 << 16 | 1 << 17;

#[test]
fn a_bot_gets_full_events_even_viewing_no_channel() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "botview", 0);
    let ch = f.general;
    let caps = json!({});
    let pkg = package(
        "org.example.log",
        "1.0.0",
        None,
        &manifest("org.example.log", "1.0.0", READ, caps),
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
    signal(
        &mut net,
        &mut bot,
        "signal.presence",
        None,
        json!({ "viewing": null }),
    );
    for i in 0..3 {
        let body = json!({ "content": format!("post {i}") });
        ok(&f.owner.call(&mut net, "message.send", Some(ch), body));
    }
    bot.pull(&mut net);
    assert_eq!(bot.events_of("message.created").len(), 3);
    assert!(bot.events_of("channel.activity").is_empty());
}
