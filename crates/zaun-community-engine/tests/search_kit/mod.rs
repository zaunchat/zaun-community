//! Helpers for the `message.search` tests: posting, searching and reading hits.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MessageId, RoleId};

use crate::support::{Client, Net, ok};

/// Posts `text` in `ch`; the clock moves 1 s first so every post has its own time.
pub fn post(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    net.clock.advance(1_000);
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

/// The raw `message.search` response.
pub fn call(net: &mut Net, who: &mut Client, body: Value) -> Value {
    who.call(net, "message.search", None, body)
}

/// The page of a search that must succeed.
pub fn search(net: &mut Net, who: &mut Client, body: Value) -> Value {
    ok(&call(net, who, body))
}

/// The texts of a page's hits, in order.
pub fn texts(page: &Value) -> Vec<String> {
    page["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["message"]["content"].as_str().unwrap().to_owned())
        .collect()
}

/// The texts `who` finds for `content`, and the total.
pub fn find(net: &mut Net, who: &mut Client, content: &str) -> (Vec<String>, u64) {
    let page = search(net, who, json!({ "content": content }));
    (texts(&page), page["total"].as_u64().unwrap())
}

/// Sets `ch`'s history policy (`{"t": t}`).
pub fn set_history(net: &mut Net, owner: &mut Client, ch: ChannelId, t: &str) {
    let body = json!({ "history": { "t": t } });
    ok(&owner.call(net, "channel.update", Some(ch), body));
}

/// A text channel `name` whose `@everyone` override denies `deny`.
pub fn channel_denying(net: &mut Net, owner: &mut Client, name: &str, deny: P) -> ChannelId {
    let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE }, "allow": "0",
        "deny": deny.bits().to_string() }]);
    let body = json!({ "kind": { "t": "text" }, "name": name, "overrides": overrides });
    let made = ok(&owner.call(net, "channel.create", None, body));
    serde_json::from_value(made["channel_id"].clone()).unwrap()
}

/// A plain text channel `name`.
pub fn channel(net: &mut Net, owner: &mut Client, name: &str) -> ChannelId {
    let body = json!({ "kind": { "t": "text" }, "name": name });
    let made = ok(&owner.call(net, "channel.create", None, body));
    serde_json::from_value(made["channel_id"].clone()).unwrap()
}

/// Whether `needle` is anywhere in `host.db` or its WAL.
pub fn on_disk(net: &Net, needle: &str) -> bool {
    let mut all = std::fs::read(&net.path).unwrap();
    if let Ok(w) = std::fs::read(net.path.with_extension("db-wal")) {
        all.extend(w);
    }
    all.windows(needle.len()).any(|w| w == needle.as_bytes())
}
