//! `reaction.list` and `reaction.clear` (specification §8.5): who reacted, paged in member-id
//! order; clearing every reaction or one emoji's, one `reaction.removed` each, audited.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::{audit_actions, channel, seed_role};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MemberId, MessageId, RoleId};

fn send(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    net.clock.advance(1_000);
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn react(net: &mut Net, by: &mut Client, ch: ChannelId, m: MessageId, emoji: &str) {
    ok(&by.call(
        net,
        "reaction.add",
        Some(ch),
        json!({ "message_id": m, "emoji": emoji }),
    ));
}

fn list(net: &mut Net, by: &mut Client, ch: ChannelId, body: Value) -> Value {
    by.call(net, "reaction.list", Some(ch), body)
}

fn clear(net: &mut Net, by: &mut Client, ch: ChannelId, body: Value) -> Value {
    by.call(net, "reaction.clear", Some(ch), body)
}

fn ids(page: &Value) -> Vec<MemberId> {
    serde_json::from_value(page["member_ids"].clone()).unwrap()
}

#[test]
fn reactions_are_listed_in_member_id_order_and_paged() {
    let mut net = Net::new();
    let mut f = community(&mut net, "List", 4);
    let ch = f.general;
    let m = send(&mut net, &mut f.owner, ch, "react to me");
    for member in &mut f.members {
        react(&mut net, member, ch, m, "👍");
    }
    react(&mut net, &mut f.owner, ch, m, "🎉");
    let mut want: Vec<MemberId> = f.members.iter().map(|c| c.member.unwrap()).collect();
    want.sort();

    let reader = &mut f.owner;
    let all = ok(&list(
        &mut net,
        reader,
        ch,
        json!({ "message_id": m, "emoji": "👍" }),
    ));
    assert_eq!(ids(&all), want);
    assert!(all.get("next").is_none(), "{all}");
    let mut seen = Vec::new();
    let mut after: Option<MemberId> = None;
    loop {
        let mut body = json!({ "message_id": m, "emoji": "👍", "limit": 3 });
        if let Some(a) = after {
            body["after"] = json!(a);
        }
        let page = ok(&list(&mut net, reader, ch, body));
        seen.extend(ids(&page));
        match page.get("next") {
            Some(next) => {
                assert_eq!(next, &json!(seen.last().unwrap()));
                after = Some(serde_json::from_value(next.clone()).unwrap());
            }
            None => break,
        }
    }
    assert_eq!(seen, want);
    let party = ok(&list(
        &mut net,
        reader,
        ch,
        json!({ "message_id": m, "emoji": "🎉" }),
    ));
    assert_eq!(ids(&party), [f.owner.member.unwrap()]);
    let none = ok(&list(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "message_id": m, "emoji": "😀" }),
    ));
    assert_eq!(none, json!({ "member_ids": [] }));
    for bad in [json!(0), json!(101)] {
        let body = json!({ "message_id": m, "emoji": "👍", "limit": bad });
        assert_eq!(code(&list(&mut net, &mut f.owner, ch, body)), "BAD_REQUEST");
    }
}

#[test]
fn listing_needs_history_and_a_hidden_message_is_not_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 1);
    let make = |net: &mut Net, owner: &mut Client, name: &str, deny: P| -> ChannelId {
        let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
            "allow": "0", "deny": deny.bits().to_string() }]);
        channel(
            net,
            owner,
            json!({ "kind": { "t": "text" }, "name": name, "overrides": overrides }),
        )
    };
    let hidden = make(&mut net, &mut f.owner, "hidden", P::VIEW_CHANNEL);
    let blind = make(&mut net, &mut f.owner, "blind", P::READ_MESSAGE_HISTORY);
    let a = send(&mut net, &mut f.owner, hidden, "a");
    let b = send(&mut net, &mut f.owner, blind, "b");
    let member = &mut f.members[0];
    let body = |m| json!({ "message_id": m, "emoji": "👍" });
    assert_eq!(code(&list(&mut net, member, hidden, body(a))), "NOT_FOUND");
    assert_eq!(code(&list(&mut net, member, blind, body(b))), "FORBIDDEN");
    // A message of another channel is NOT_FOUND here.
    let general = f.general;
    assert_eq!(code(&list(&mut net, member, general, body(a))), "NOT_FOUND");
}

#[test]
fn clearing_needs_manage_messages_emits_one_removal_each_and_is_audited() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Clear", 3);
    let (ch, c) = (f.general, f.genesis.community_id);
    let m = send(&mut net, &mut f.owner, ch, "busy message");
    for member in &mut f.members {
        react(&mut net, member, ch, m, "👍");
    }
    react(&mut net, &mut f.members[0], ch, m, "🎉");
    react(&mut net, &mut f.members[1], ch, m, "🎉");

    // Without MANAGE_MESSAGES: refused, naming the bit.
    let refused = clear(&mut net, &mut f.members[2], ch, json!({ "message_id": m }));
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(
        refused["error"]["missing"],
        json!(P::MANAGE_MESSAGES.bits().to_string())
    );

    // One emoji: only its reactions go, each announced on its own.
    seed_role(&net, c, f.members[2].member, P::MANAGE_MESSAGES, 1);
    f.members[0].pull(&mut net);
    f.members[0].events.clear();
    ok(&clear(
        &mut net,
        &mut f.members[2],
        ch,
        json!({ "message_id": m, "emoji": "🎉" }),
    ));
    f.members[0].pull(&mut net);
    let removed = f.members[0].events_of("reaction.removed");
    assert_eq!(removed.len(), 2, "{removed:?}");
    let mut who: Vec<Value> = removed
        .iter()
        .map(|e| e["body"]["member_id"].clone())
        .collect();
    who.sort_by_key(Value::to_string);
    let mut want = vec![json!(f.members[0].member), json!(f.members[1].member)];
    want.sort_by_key(Value::to_string);
    assert_eq!(who, want);
    assert!(removed.iter().all(|e| e["body"]["emoji"] == "🎉"
        && e["body"]["message_id"] == json!(m)
        && e["channel_id"] == json!(ch)));
    let left = ok(&list(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "message_id": m, "emoji": "👍" }),
    ));
    assert_eq!(ids(&left).len(), 3);

    // Everything: the rest go.
    f.members[0].events.clear();
    ok(&clear(
        &mut net,
        &mut f.members[2],
        ch,
        json!({ "message_id": m }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("reaction.removed").len(), 3);
    let history = ok(&f.owner.call(
        &mut net,
        "message.history",
        Some(ch),
        json!({ "limit": 10 }),
    ));
    let reactions = &history["messages"][0]["reactions"];
    assert!(
        reactions.is_null() || reactions == &json!([]),
        "{reactions}"
    );

    // Clearing nothing changes nothing: no event, no audit entry.
    f.members[0].events.clear();
    ok(&clear(
        &mut net,
        &mut f.members[2],
        ch,
        json!({ "message_id": m }),
    ));
    f.members[0].pull(&mut net);
    assert!(f.members[0].events_of("reaction.removed").is_empty());
    let actions = audit_actions(&net, c);
    assert_eq!(
        actions.iter().filter(|a| *a == "reaction.clear").count(),
        2,
        "{actions:?}"
    );
    let entries = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({ "limit": 10, "action": "reaction.clear" }),
    ));
    let newest = &entries["entries"][0];
    assert_eq!(newest["target"]["t"], "message");
    assert_eq!(newest["target"]["c"], json!(m));
    assert_eq!(newest["actor_id"], json!(f.members[2].member));
    let older = &entries["entries"][1];
    let changes = older["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|ch| ch["field"] == "emoji" && ch["old"] == "🎉")
    );
    assert!(
        changes
            .iter()
            .any(|ch| ch["field"] == "reactions" && ch["old"] == 2)
    );
}

#[test]
fn clearing_a_message_the_moderator_cannot_read_is_not_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Unread", 1);
    let c = f.genesis.community_id;
    let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
        "allow": "0", "deny": P::READ_MESSAGE_HISTORY.bits().to_string() }]);
    let blind = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "blind", "overrides": overrides }),
    );
    let m = send(&mut net, &mut f.owner, blind, "old news");
    react(&mut net, &mut f.owner, blind, m, "👍");
    seed_role(&net, c, f.members[0].member, P::MANAGE_MESSAGES, 1);
    let resp = clear(
        &mut net,
        &mut f.members[0],
        blind,
        json!({ "message_id": m }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
    let gone = send(&mut net, &mut f.owner, f.general, "gone");
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(f.general),
        json!({ "message_id": gone }),
    ));
    let general = f.general;
    let resp = clear(
        &mut net,
        &mut f.owner,
        general,
        json!({ "message_id": gone }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
}
