//! Messages the retention sweep removes reach a connected bot as `messages.bulk_deleted`
//! from the host, so a bot that kept their content can drop it (specification §8.2, §8.13).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::World;
use serde_json::json;
use support::ok;

#[test]
fn a_bot_hears_of_the_messages_retention_removed() {
    let mut w = World::new();
    ok(&w.call(
        2,
        "channel.update",
        json!({ "retention": { "max_age_s": null, "max_count": 1 } }),
    ));
    let mut sent = Vec::new();
    for text in ["a", "b", "c"] {
        sent.push(ok(&w.call(1, "message.send", json!({ "content": text })))["message_id"].clone());
    }
    w.pull();
    w.bot().events.clear();
    w.net.advance(60_000);
    w.pull();
    let gone = w
        .last(0, "messages.bulk_deleted")
        .expect("the bot is told what retention removed");
    assert!(gone["actor_id"].is_null(), "from the host: {gone}");
    assert_eq!(gone["channel_id"], json!(w.general()));
    let ids = gone["body"]["message_ids"].as_array().unwrap();
    assert!(ids.contains(&sent[0]) && ids.contains(&sent[1]), "{gone}");
    assert!(!ids.contains(&sent[2]));
}
