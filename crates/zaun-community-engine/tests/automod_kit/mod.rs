//! AutoMod in tests (§8.17): rules made through `automod.rules.create`, posts, the alerts a
//! channel received and the `automod.triggered` audit rows.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::ids::{ChannelId, CommunityId};

use crate::admin_common::{channel, deny_view_everyone, raw};
use crate::support::{Client, Net, ok};

/// Creates a rule as `who`; returns the rule.
pub fn rule(net: &mut Net, who: &mut Client, body: Value) -> Value {
    ok(&who.call(net, "automod.rules.create", None, body))
}

/// A keyword rule blocking `keywords` with `message`, alerting in `alert` when given.
pub fn keyword_rule(
    net: &mut Net,
    who: &mut Client,
    keywords: &[&str],
    message: &str,
    alert: Option<ChannelId>,
) -> Value {
    let mut actions = vec![json!({"t": "block", "message": message})];
    if let Some(ch) = alert {
        actions.push(json!({"t": "alert", "channel_id": ch}));
    }
    rule(
        net,
        who,
        json!({"name": "words", "trigger": {"t": "keyword", "keywords": keywords}, "actions": actions}),
    )
}

/// A text channel only the owner (and administrators) can see, for alerts.
pub fn mod_channel(net: &mut Net, owner: &mut Client) -> ChannelId {
    channel(
        net,
        owner,
        json!({"kind": {"t": "text"}, "name": "mod-log", "overrides": deny_view_everyone()}),
    )
}

/// Posts `content` in `ch` as `who`; returns the raw response.
pub fn post(net: &mut Net, who: &mut Client, ch: ChannelId, content: &str) -> Value {
    who.call(
        net,
        "message.send",
        Some(ch),
        json!({"content": content, "attachments": []}),
    )
}

/// The `error.reason` of a refusal.
pub fn reason(resp: &Value) -> String {
    assert_eq!(resp["ok"], false, "expected an error, got {resp}");
    resp["error"]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The `automod.alert` events `who` received (pulls first).
pub fn alerts(net: &mut Net, who: &mut Client) -> Vec<Value> {
    who.pull(net);
    who.events_of("automod.alert")
}

/// `(actor, channel, changes)` of each `automod.triggered` audit row of `c`, oldest first.
pub fn triggered(net: &Net, c: CommunityId) -> Vec<(Vec<u8>, Option<Vec<u8>>, Value)> {
    let conn = raw(net);
    let mut stmt = conn
        .prepare(
            "SELECT actor_member_id, channel_id, changes FROM audit_log \
             WHERE community_id = ?1 AND action = 'automod.triggered' ORDER BY seq",
        )
        .unwrap();
    stmt.query_map([c.as_bytes()], |r| {
        let changes: String = r.get(2)?;
        Ok((
            r.get(0)?,
            r.get(1)?,
            serde_json::from_str(&changes).unwrap(),
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// The contents of `ch`'s history as `who` reads it, oldest first.
pub fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<String> {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 100})));
    let mut msgs: Vec<&Value> = page["messages"].as_array().unwrap().iter().collect();
    msgs.sort_by_key(|m| m["sequence"].as_u64());
    msgs.iter()
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}
