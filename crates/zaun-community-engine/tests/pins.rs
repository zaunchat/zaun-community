//! Pinned messages (specification §8.5 `message.pin`, `message.unpin`, `channel.pins`):
//! `PIN_MESSAGES`, the pin notice, events, idempotency, the 250 limit, pages, removal with the
//! message and the audit log.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::{audit_actions, seed_role};
use serde_json::{Value, json};
use support::{Client, Net, code, community, invite, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MessageId, RoleId};

fn send(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    net.clock.advance(1_000);
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn pin(net: &mut Net, by: &mut Client, ch: ChannelId, m: MessageId) -> Value {
    by.call(net, "message.pin", Some(ch), json!({ "message_id": m }))
}

fn unpin(net: &mut Net, by: &mut Client, ch: ChannelId, m: MessageId) -> Value {
    by.call(net, "message.unpin", Some(ch), json!({ "message_id": m }))
}

fn pins(net: &mut Net, by: &mut Client, ch: ChannelId, body: Value) -> Value {
    by.call(net, "channel.pins", Some(ch), body)
}

/// The contents of a pins page, newest pin first.
fn pinned_texts(page: &Value) -> Vec<String> {
    page["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["message"]["content"].as_str().unwrap().to_owned())
        .collect()
}

fn history(net: &mut Net, by: &mut Client, ch: ChannelId) -> Vec<Value> {
    let page = ok(&by.call(net, "message.history", Some(ch), json!({ "limit": 100 })));
    page["messages"].as_array().unwrap().clone()
}

fn id_json(m: MessageId) -> Value {
    serde_json::to_value(m).unwrap()
}

#[test]
fn a_pin_is_announced_noticed_listed_and_audited_and_an_unpin_undoes_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pins", 2);
    let ch = f.general;
    let c = f.genesis.community_id;
    let m = send(&mut net, &mut f.owner, ch, "remember this");
    let pinner = &mut f.members[0];
    seed_role(&net, c, pinner.member, P::PIN_MESSAGES, 1);
    ok(&pin(&mut net, pinner, ch, m));
    let by = serde_json::to_value(pinner.member.unwrap()).unwrap();

    // Every viewer hears the pin on the channel stream, then the notice.
    let reader = &mut f.members[1];
    reader.pull(&mut net);
    let heard = reader.events_of("channel.pins_updated");
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["stream"], "channel");
    assert_eq!(heard[0]["channel_id"], json!(ch));
    let body = &heard[0]["body"];
    assert_eq!(body["message_id"], id_json(m));
    assert_eq!(body["pinned"], true);
    assert_eq!(body["pinned_by"], by);
    let pinned_at = body["pinned_at"].as_u64().unwrap();
    let notice = reader
        .events_of("message.created")
        .into_iter()
        .find(|e| e["body"]["kind"] == "pin")
        .expect("a pin notice");
    assert_eq!(notice["body"]["reference"], id_json(m));
    assert_eq!(notice["body"]["author_id"], by);
    assert_eq!(notice["body"]["content"], "");
    assert!(notice["sequence"].as_u64() > heard[0]["sequence"].as_u64());

    // The message object says it is pinned; the notice is in history as a system message.
    let messages = history(&mut net, reader, ch);
    let original = messages
        .iter()
        .find(|x| x["message_id"] == id_json(m))
        .unwrap();
    assert_eq!(original["pinned"], true);
    let shown = messages.iter().find(|x| x["kind"] == "pin").unwrap();
    assert_eq!(shown["reference"], id_json(m));
    assert!(shown.get("pinned").is_none(), "absent when false: {shown}");

    // channel.pins lists it with its time and pinner.
    let page = ok(&pins(&mut net, reader, ch, json!({})));
    assert_eq!(page["has_more"], false);
    let listed = &page["pins"][0];
    assert_eq!(listed["pinned_at"].as_u64(), Some(pinned_at));
    assert_eq!(listed["pinned_by"], by);
    assert_eq!(listed["message"]["content"], "remember this");
    assert_eq!(listed["message"]["pinned"], true);

    // Unpinning: an event with no time or pinner, no notice, an empty list.
    reader.events.clear();
    let pinner = &mut f.members[0];
    ok(&unpin(&mut net, pinner, ch, m));
    let reader = &mut f.members[1];
    reader.pull(&mut net);
    let heard = reader.events_of("channel.pins_updated");
    assert_eq!(heard.len(), 1);
    assert_eq!(
        heard[0]["body"],
        json!({ "message_id": m, "pinned": false })
    );
    assert!(reader.events_of("message.created").is_empty());
    assert_eq!(
        ok(&pins(&mut net, reader, ch, json!({})))["pins"],
        json!([])
    );
    let messages = history(&mut net, reader, ch);
    let original = messages
        .iter()
        .find(|x| x["message_id"] == id_json(m))
        .unwrap();
    assert!(original.get("pinned").is_none());

    // Both are audited, against the message, and the log filters by them.
    let actions = audit_actions(&net, c);
    assert!(
        actions.ends_with(&["message.pin".to_owned(), "message.unpin".to_owned()]),
        "{actions:?}"
    );
    let only = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({ "limit": 10, "action": "message.pin" }),
    ));
    let entries = only["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{only}");
    assert_eq!(entries[0]["target"]["t"], "message");
}

#[test]
fn pinning_needs_pin_messages_in_the_channel_and_manage_messages_is_not_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Perms", 2);
    let (ch, c) = (f.general, f.genesis.community_id);
    let m = send(&mut net, &mut f.owner, ch, "hello");
    let member = &mut f.members[0];
    let refused = pin(&mut net, member, ch, m);
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(
        refused["error"]["missing"],
        json!(P::PIN_MESSAGES.bits().to_string())
    );
    assert_eq!(code(&unpin(&mut net, member, ch, m)), "FORBIDDEN");
    // A role made now with MANAGE_MESSAGES alone does not pin: the bits are separate (only
    // migration 0027 copied one to the other).
    seed_role(&net, c, member.member, P::MANAGE_MESSAGES, 1);
    assert_eq!(code(&pin(&mut net, member, ch, m)), "FORBIDDEN");
    let other = &mut f.members[1];
    let role = seed_role(&net, c, other.member, P::PIN_MESSAGES, 2);
    ok(&pin(&mut net, other, ch, m));
    // A channel override that denies the bit to the role takes it away there.
    let overrides = json!([{ "target": { "t": "role", "c": role }, "allow": "0",
        "deny": P::PIN_MESSAGES.bits().to_string() }]);
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        json!({ "set": overrides, "remove": [] }),
    ));
    let other = &mut f.members[1];
    assert_eq!(code(&unpin(&mut net, other, ch, m)), "FORBIDDEN");
    // The owner always may.
    ok(&unpin(&mut net, &mut f.owner, ch, m));
}

#[test]
fn reading_pins_needs_read_message_history_and_a_hidden_channel_is_not_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Read", 1);
    let make = |net: &mut Net, owner: &mut Client, name: &str, deny: P| -> ChannelId {
        let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
            "allow": "0", "deny": deny.bits().to_string() }]);
        let body = json!({ "kind": { "t": "text" }, "name": name, "overrides": overrides });
        let made = ok(&owner.call(net, "channel.create", None, body));
        serde_json::from_value(made["channel_id"].clone()).unwrap()
    };
    let no_history = make(
        &mut net,
        &mut f.owner,
        "no-history",
        P::READ_MESSAGE_HISTORY,
    );
    let hidden = make(&mut net, &mut f.owner, "hidden", P::VIEW_CHANNEL);
    let member = &mut f.members[0];
    assert_eq!(
        code(&pins(&mut net, member, no_history, json!({}))),
        "FORBIDDEN"
    );
    assert_eq!(
        code(&pins(&mut net, member, hidden, json!({}))),
        "NOT_FOUND"
    );
    // The body may name the channel instead of the envelope.
    let general = f.general;
    let page = ok(&member.call(
        &mut net,
        "channel.pins",
        None,
        json!({ "channel_id": general }),
    ));
    assert_eq!(page, json!({ "pins": [], "has_more": false }));
    // A message in a hidden channel cannot be pinned by someone who cannot see it.
    let m = send(&mut net, &mut f.owner, hidden, "secret");
    let c = f.genesis.community_id;
    let member = &mut f.members[0];
    seed_role(&net, c, member.member, P::PIN_MESSAGES, 1);
    assert_eq!(code(&pin(&mut net, member, hidden, m)), "NOT_FOUND");
}

#[test]
fn pinning_twice_or_unpinning_an_unpinned_message_changes_nothing() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Twice", 1);
    let (ch, c) = (f.general, f.genesis.community_id);
    let m = send(&mut net, &mut f.owner, ch, "once");
    ok(&unpin(&mut net, &mut f.owner, ch, m));
    ok(&pin(&mut net, &mut f.owner, ch, m));
    net.clock.advance(1_000);
    ok(&pin(&mut net, &mut f.owner, ch, m));
    let reader = &mut f.members[0];
    reader.pull(&mut net);
    assert_eq!(reader.events_of("channel.pins_updated").len(), 1);
    let notices = reader
        .events_of("message.created")
        .into_iter()
        .filter(|e| e["body"]["kind"] == "pin")
        .count();
    assert_eq!(notices, 1);
    let actions = audit_actions(&net, c);
    assert_eq!(actions.iter().filter(|a| *a == "message.pin").count(), 1);
    assert_eq!(actions.iter().filter(|a| *a == "message.unpin").count(), 0);
    let page = ok(&pins(&mut net, reader, ch, json!({})));
    assert_eq!(page["pins"].as_array().unwrap().len(), 1);
}

#[test]
fn a_notice_cannot_be_pinned_or_edited_and_a_deleted_message_cannot_be_pinned() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Notice", 0);
    let ch = f.general;
    let m = send(&mut net, &mut f.owner, ch, "pinned");
    ok(&pin(&mut net, &mut f.owner, ch, m));
    let notice = history(&mut net, &mut f.owner, ch)
        .into_iter()
        .find(|x| x["kind"] == "pin")
        .unwrap();
    let id: MessageId = serde_json::from_value(notice["message_id"].clone()).unwrap();
    // It has no text to find: a search by its author finds only the pinned message.
    let owner = f.owner.member.unwrap();
    let found = ok(&f.owner.call(
        &mut net,
        "message.search",
        None,
        json!({ "author_ids": [owner] }),
    ));
    assert_eq!(found["total"], 1, "{found}");
    assert_eq!(found["hits"][0]["message"]["pinned"], true);
    let refused = pin(&mut net, &mut f.owner, ch, id);
    assert_eq!(code(&refused), "CONFLICT");
    assert_eq!(refused["error"]["reason"], "invalid_state");
    let edit = f.owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({ "message_id": id, "content": "rewritten" }),
    );
    assert_eq!(code(&edit), "CONFLICT");
    // Its author may delete it, as any message.
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({ "message_id": id }),
    ));
    let gone = send(&mut net, &mut f.owner, ch, "gone");
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({ "message_id": gone }),
    ));
    assert_eq!(code(&pin(&mut net, &mut f.owner, ch, gone)), "NOT_FOUND");
    assert_eq!(code(&unpin(&mut net, &mut f.owner, ch, gone)), "NOT_FOUND");
    // A message of another channel is not one of this channel's.
    let body = json!({ "kind": { "t": "text" }, "name": "other" });
    let made = ok(&f.owner.call(&mut net, "channel.create", None, body));
    let other: ChannelId = serde_json::from_value(made["channel_id"].clone()).unwrap();
    assert_eq!(code(&pin(&mut net, &mut f.owner, other, m)), "NOT_FOUND");
}

#[test]
fn deleting_or_expiring_a_pinned_message_removes_its_pin() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Gone", 1);
    let ch = f.general;
    let deleted = send(&mut net, &mut f.owner, ch, "deleted");
    let kept = send(&mut net, &mut f.owner, ch, "kept");
    ok(&pin(&mut net, &mut f.owner, ch, deleted));
    ok(&pin(&mut net, &mut f.owner, ch, kept));
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({ "message_id": deleted }),
    ));
    let reader = &mut f.members[0];
    let page = ok(&pins(&mut net, reader, ch, json!({})));
    assert_eq!(pinned_texts(&page), ["kept"]);
    // Retention takes the message and its pin with it.
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "retention": { "max_age_s": 3600, "max_count": null } }),
    ));
    net.advance(2 * 3_600_000);
    let reader = &mut f.members[0];
    let page = ok(&pins(&mut net, reader, ch, json!({})));
    assert_eq!(page["pins"], json!([]));
    // The slot is free again: deletion never left a pin behind to count.
    let fresh = send(&mut net, &mut f.owner, ch, "fresh");
    ok(&pin(&mut net, &mut f.owner, ch, fresh));
}

#[test]
fn pins_page_newest_first_with_distinct_times_and_a_cursor() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pages", 1);
    let ch = f.general;
    let mut ids = Vec::new();
    for n in 1..=5 {
        ids.push(send(&mut net, &mut f.owner, ch, &format!("m{n}")));
    }
    // All five at one instant: each still gets a time of its own.
    for m in &ids {
        ok(&pin(&mut net, &mut f.owner, ch, *m));
    }
    let reader = &mut f.members[0];
    let mut seen = Vec::new();
    let mut before: Option<u64> = None;
    let mut pages = 0;
    loop {
        let mut body = json!({ "limit": 2 });
        if let Some(b) = before {
            body["before"] = json!(b);
        }
        let page = ok(&pins(&mut net, reader, ch, body));
        pages += 1;
        seen.extend(pinned_texts(&page));
        let last = page["pins"].as_array().unwrap().last().cloned();
        if page["has_more"] == false {
            break;
        }
        before = last.unwrap()["pinned_at"].as_u64();
    }
    assert_eq!(pages, 3);
    assert_eq!(seen, ["m5", "m4", "m3", "m2", "m1"]);
    let all = ok(&pins(&mut net, reader, ch, json!({})));
    let times: Vec<u64> = all["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["pinned_at"].as_u64().unwrap())
        .collect();
    assert!(times.windows(2).all(|w| w[0] > w[1]), "{times:?}");
    for bad in [json!({ "limit": 0 }), json!({ "limit": 51 })] {
        assert_eq!(code(&pins(&mut net, reader, ch, bad)), "BAD_REQUEST");
    }
}

#[test]
fn a_channel_holds_at_most_250_pins() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Limit", 0);
    let ch = f.general;
    let mut ids = Vec::new();
    for n in 0..251 {
        ids.push(send(&mut net, &mut f.owner, ch, &format!("m{n}")));
    }
    for m in &ids[..250] {
        net.clock.advance(1_000);
        ok(&pin(&mut net, &mut f.owner, ch, *m));
    }
    let refused = pin(&mut net, &mut f.owner, ch, ids[250]);
    assert_eq!(code(&refused), "CONFLICT");
    assert_eq!(refused["error"]["reason"], "limit_reached");
    // A pinned message pins again at the limit (nothing changes), and an unpin frees a slot.
    ok(&pin(&mut net, &mut f.owner, ch, ids[0]));
    ok(&unpin(&mut net, &mut f.owner, ch, ids[0]));
    ok(&pin(&mut net, &mut f.owner, ch, ids[250]));
    let page = ok(&pins(&mut net, &mut f.owner, ch, json!({})));
    assert_eq!(page["pins"].as_array().unwrap().len(), 50);
    assert_eq!(page["has_more"], true);
    assert_eq!(page["pins"][0]["message"]["content"], "m250");
}

#[test]
fn pins_follow_the_history_rules_of_the_reader() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 0);
    let (ch, c) = (f.general, f.genesis.community_id);
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "history": { "t": "since_joined" } }),
    ));
    let link = invite(&mut net, &mut f.owner);
    let old = send(&mut net, &mut f.owner, ch, "before you came");
    ok(&pin(&mut net, &mut f.owner, ch, old));
    net.clock.advance(1_000);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    seed_role(&net, c, late.member, P::PIN_MESSAGES, 1);
    let new = send(&mut net, &mut f.owner, ch, "after");
    ok(&pin(&mut net, &mut f.owner, ch, new));
    // The pin of a message its history hides is not listed, nor can it be unpinned.
    let page = ok(&pins(&mut net, &mut late, ch, json!({})));
    assert_eq!(pinned_texts(&page), ["after"]);
    assert_eq!(page["has_more"], false);
    assert_eq!(code(&unpin(&mut net, &mut late, ch, old)), "NOT_FOUND");
    assert_eq!(code(&pin(&mut net, &mut late, ch, old)), "NOT_FOUND");
    ok(&unpin(&mut net, &mut late, ch, new));
    // The owner still sees the old one.
    let page = ok(&pins(&mut net, &mut f.owner, ch, json!({})));
    assert_eq!(pinned_texts(&page), ["before you came"]);
}

#[test]
fn a_timed_out_pinner_is_told_so() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Timeout", 1);
    let (ch, c) = (f.general, f.genesis.community_id);
    let m = send(&mut net, &mut f.owner, ch, "hello");
    let member = f.members[0].member;
    seed_role(&net, c, member, P::PIN_MESSAGES, 1);
    let until = net.clock_now() + 3_600_000;
    ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({ "member_id": member, "until": until }),
    ));
    let refused = pin(&mut net, &mut f.members[0], ch, m);
    assert_eq!(code(&refused), "TIMED_OUT", "{refused}");
    // Reading pins needs only what a timeout keeps.
    ok(&pins(&mut net, &mut f.members[0], ch, json!({})));
}
