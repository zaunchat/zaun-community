//! `command.set`, `command.list` and slash-command interactions (specification §8.14).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::{World, err};
use serde_json::{Value, json};
use support::ok;

fn echo() -> Value {
    json!([
        {"name": "echo", "description": "Echo", "options": [
            {"type": 3, "name": "text", "description": "What", "required": true, "max_length": 10},
            {"type": 6, "name": "who", "description": "Whom"}
        ]},
        {"type": 2, "name": "Profile"}
    ])
}

#[test]
fn only_bots_set_commands_and_ids_stay() {
    let mut w = World::new();
    assert_eq!(
        err(&w.call(1, "command.set", json!({"commands": echo()}))),
        "FORBIDDEN"
    );
    let first = w.set_commands(echo());
    let again = w.set_commands(echo());
    assert_eq!(first[0]["command_id"], again[0]["command_id"]);
    w.pull();
    assert!(w.last(1, "command.updated").is_some());
    let list = ok(&w.call(1, "command.list", json!({})));
    assert_eq!(list["commands"].as_array().unwrap().len(), 2);
    assert_eq!(list["commands"][0]["bot_id"], json!(w.bot_id));
}

#[test]
fn slash_command_reaches_the_bot_and_its_reply_the_channel() {
    let mut w = World::new();
    let cmds = w.set_commands(echo());
    let person = w.fx.members[1].member.unwrap();
    let id = w.invoke(
        1,
        &cmds[0]["command_id"],
        json!([
            {"name": "text", "type": 3, "value": "hi"}, {"name": "who", "type": 6, "value": person}
        ]),
    );
    let got = w
        .last(0, "interaction.created")
        .expect("bot got the interaction");
    assert_eq!(got["body"]["data"]["options"][0]["value"], "hi");
    assert!(got["body"]["data"]["resolved"]["members"][person.to_b64()].is_object());
    let resp = ok(&w.respond(&id, 4, json!({"content": "hi back"})));
    assert!(resp["message_id"].is_string());
    let created = w.last(1, "message.created").unwrap();
    assert_eq!(created["body"]["interaction_metadata"]["name"], "echo");
    assert_eq!(
        err(&w.respond(&id, 4, json!({"content": "twice"}))),
        "CONFLICT"
    );
}

#[test]
fn options_are_checked_against_the_definition() {
    let mut w = World::new();
    let cmds = w.set_commands(echo());
    let call = |w: &mut World, options| {
        let body =
            json!({"type": 2, "data": {"command_id": cmds[0]["command_id"], "options": options}});
        w.call(1, "interaction.create", body)
    };
    assert_eq!(err(&call(&mut w, json!([]))), "BAD_REQUEST");
    assert_eq!(
        err(&call(
            &mut w,
            json!([{"name": "text", "type": 3, "value": "far too long text"}])
        )),
        "BAD_REQUEST"
    );
    assert_eq!(
        err(&call(
            &mut w,
            json!([{"name": "text", "type": 4, "value": 3}])
        )),
        "BAD_REQUEST"
    );
    assert_eq!(
        err(&call(
            &mut w,
            json!([{"name": "nope", "type": 3, "value": "x"}])
        )),
        "BAD_REQUEST"
    );
    ok(&call(
        &mut w,
        json!([{"name": "text", "type": 3, "value": "ok"}]),
    ));
}

#[test]
fn owner_only_commands() {
    let mut w = World::new();
    let cmds = w.set_commands(
        json!([{"name": "admin", "description": "Admin", "default_member_permissions": "0"}]),
    );
    let body = json!({"type": 2, "data": {"command_id": cmds[0]["command_id"]}});
    assert_eq!(
        err(&w.call(1, "interaction.create", body.clone())),
        "FORBIDDEN"
    );
    ok(&w.call(2, "interaction.create", body));
}

#[test]
fn others_cannot_answer_and_late_answers_fail() {
    let mut w = World::new();
    let cmds = w.set_commands(echo());
    let id = w.invoke(
        1,
        &cmds[0]["command_id"],
        json!([{"name": "text", "type": 3, "value": "x"}]),
    );
    let by_person = w.call(
        1,
        "interaction.respond",
        json!({"interaction_id": id, "type": 4, "data": {"content": "no"}}),
    );
    assert_eq!(err(&by_person), "FORBIDDEN");
    // An external bot's silent interaction is deferred for it (interactions_auto_defer.rs);
    // a hosted bot's is its runtime's to defer, and times out when it does not.
    let db = rusqlite::Connection::open(&w.net.path).unwrap();
    // A hosted bot's row names its package; none is needed here.
    db.execute_batch(
        "PRAGMA foreign_keys = OFF; \
         UPDATE bots SET kind = 'hosted', package_sha3 = randomblob(32);",
    )
    .unwrap();
    w.net.advance(3_500);
    w.pull();
    let failed = w
        .last(1, "interaction.failed")
        .expect("the invoker learns it failed");
    assert_eq!(failed["body"]["reason"], "timeout");
    assert_eq!(failed["channel_id"], json!(w.general()));
    assert_eq!(
        err(&w.respond(&id, 4, json!({"content": "late"}))),
        "CONFLICT"
    );
}

#[test]
fn autocomplete_suggestions_reach_the_invoker() {
    let mut w = World::new();
    let cmds = w.set_commands(json!([{"name": "find", "description": "Find", "options": [
        {"type": 3, "name": "q", "description": "Query", "required": true, "autocomplete": true}]}]));
    let body = json!({"type": 4, "data": {"command_id": cmds[0]["command_id"],
        "options": [{"name": "q", "type": 3, "value": "ab", "focused": true}]}});
    let id = ok(&w.call(1, "interaction.create", body))["interaction_id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pull();
    assert_eq!(
        err(&w.respond(&id, 4, json!({"content": "x"}))),
        "BAD_REQUEST"
    );
    ok(&w.respond(
        &id,
        8,
        json!({"choices": [{"name": "abc", "value": "abc"}]}),
    ));
    let got = w.last(1, "interaction.autocomplete").unwrap();
    assert_eq!(got["body"]["choices"][0]["value"], "abc");
    assert!(w.last(2, "interaction.autocomplete").is_none());
}

#[test]
fn an_unreachable_bot_fails_at_once() {
    let mut w = World::new();
    let cmds = w.set_commands(echo());
    let tref = w.bot().tref.clone();
    w.net
        .feed(zaun_community_engine::transport::Inbound::Closed(tref));
    let id = w.invoke(
        1,
        &cmds[0]["command_id"],
        json!([{"name": "text", "type": 3, "value": "x"}]),
    );
    let failed = w.last(1, "interaction.failed").unwrap();
    assert_eq!(failed["body"]["interaction_id"], id);
    assert_eq!(failed["body"]["reason"], "bot_unavailable");
}

/// External bots (audit M8): the owner grants them capabilities within the ceiling (never
/// permission bits), `sync.events` strips content as live delivery does, and they cannot
/// report.
#[test]
fn external_bots_take_grants_get_stripped_history_and_cannot_report() {
    let mut w = World::with_bots();
    let bot_id = w.bot_id;
    let grant = |w: &mut World, body: Value| {
        let mut b = body;
        b["bot_id"] = json!(bot_id);
        w.call(2, "bot.grant", b)
    };
    let card = ok(&grant(&mut w, json!({"capabilities": {"members": true}})));
    assert_eq!(card["capabilities"]["members"], true);
    assert_eq!(
        err(&grant(&mut w, json!({"permissions": "1"}))),
        "BAD_REQUEST"
    );
    // A person's message reaches the bot's catch-up without content.
    ok(&w.call(1, "message.send", json!({"content": "private words"})));
    let page = ok(&w.call(
        0,
        "sync.events",
        json!({"stream": "channel", "channel_id": w.general(), "after": 0, "limit": 50}),
    ));
    let events = page["events"].as_array().unwrap();
    let message = events
        .iter()
        .find(|e| e["type"] == "message.created")
        .expect("the message");
    assert_eq!(message["body"]["content"], "", "{message}");
    let person = w.fx.members[1].member.unwrap();
    let report = w.call(
        0,
        "report.create",
        json!({"category": {"t": "harassment"}, "description": "rude",
            "target": {"t": "member", "c": person}, "evidence_message_ids": []}),
    );
    assert_eq!(err(&report), "FORBIDDEN");
}

/// A bot sets its commands on every start: an unchanged list sends no `command.updated`.
#[test]
fn an_unchanged_command_list_is_not_announced_again() {
    let mut w = World::new();
    let list = json!([{"name": "ping", "description": "Ping"}]);
    w.set_commands(list.clone());
    w.pull();
    let before = w.fx.members[1].events_of("command.updated").len();
    assert_eq!(before, 1);
    w.set_commands(list);
    w.pull();
    assert_eq!(w.fx.members[1].events_of("command.updated").len(), before);
    w.set_commands(json!([{"name": "pong", "description": "Pong"}]));
    w.pull();
    assert_eq!(
        w.fx.members[1].events_of("command.updated").len(),
        before + 1
    );
}
