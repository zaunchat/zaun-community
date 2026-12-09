//! Role and `@everyone` mentions (specification §8.5): `everyone` and non-mentionable roles
//! notify only with `MENTION_EVERYONE`, unknown roles are dropped, and `message.history`
//! returns the mentions the host honoured, as `message.created` carried them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_protocol::ids::RoleId;

fn role(net: &mut Net, owner: &mut Client, name: &str, mentionable: bool) -> Value {
    let body = json!({ "name": name, "mentionable": mentionable });
    ok(&owner.call(net, "role.create", None, body))["role_id"].clone()
}

fn mentions_of(events: &[Value], content: &str) -> Value {
    let e = events.iter().find(|e| e["body"]["content"] == content);
    e.unwrap()["body"]["mentions"].clone()
}

#[test]
fn mass_mentions_need_mention_everyone_and_history_keeps_what_was_honoured() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Roles", 2);
    let ch = Some(f.general);
    let open = role(&mut net, &mut f.owner, "helpers", true);
    let closed = role(&mut net, &mut f.owner, "staff", false);
    let unknown = json!(RoleId::random().unwrap());
    let target = json!(f.members[1].member.unwrap());
    let asked = json!({
        "everyone": true,
        "members": [target],
        "roles": [closed, unknown, open],
    });
    // A member without MENTION_EVERYONE (the default @everyone has none).
    let body = json!({ "content": "plain member", "mentions": asked });
    ok(&f.members[0].call(&mut net, "message.send", ch, body));
    let body = json!({ "content": "owner", "mentions": asked });
    ok(&f.owner.call(&mut net, "message.send", ch, body));
    let viewer = &mut f.members[1];
    viewer.pull(&mut net);
    let live = viewer.events_of("message.created");
    let plain = json!({ "everyone": false, "members": [target], "roles": [open] });
    let mass = json!({ "everyone": true, "members": [target], "roles": [closed, open] });
    assert_eq!(mentions_of(&live, "plain member"), plain);
    assert_eq!(mentions_of(&live, "owner"), mass);

    let page = ok(&viewer.call(&mut net, "message.history", ch, json!({ "limit": 10 })));
    let stored = page["messages"].as_array().unwrap();
    assert_eq!(mentions_of_page(stored, "plain member"), plain);
    assert_eq!(mentions_of_page(stored, "owner"), mass);

    // A tombstone keeps no mentions.
    let id = stored.iter().find(|m| m["content"] == "owner").unwrap()["message_id"].clone();
    ok(&f
        .owner
        .call(&mut net, "message.delete", ch, json!({ "message_id": id })));
    let conn = Connection::open(&net.path).unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT count(*) FROM messages WHERE deleted_at IS NOT NULL AND mentions IS NOT NULL",
            params![],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    assert!(net.engine.take_diagnostics().is_empty());
}

fn mentions_of_page(messages: &[Value], content: &str) -> Value {
    let m = messages.iter().find(|m| m["content"] == content);
    m.unwrap()["mentions"].clone()
}

#[test]
fn a_message_without_mentions_reads_back_with_none() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 0);
    let ch = Some(f.general);
    ok(&f
        .owner
        .call(&mut net, "message.send", ch, json!({ "content": "hello" })));
    let page = ok(&f
        .owner
        .call(&mut net, "message.history", ch, json!({ "limit": 1 })));
    assert_eq!(
        page["messages"][0]["mentions"],
        json!({ "everyone": false, "members": [], "roles": [] })
    );
}
