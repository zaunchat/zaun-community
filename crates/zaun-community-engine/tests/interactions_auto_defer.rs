//! The engine defers an external bot's interaction 2.5 s after it created it, as the hosted
//! runtime does for hosted bots (specification §8.14): ephemeral type 5 for a command, type 6
//! for a component. A hosted bot's interaction is the runtime's to defer and still times out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::{World, err};
use serde_json::{Value, json};
use support::ok;

fn ping(w: &mut World) -> Value {
    w.set_commands(json!([{"name": "ping", "description": "Ping"}]))[0]["command_id"].clone()
}

fn state(w: &World, id: &str) -> String {
    let db = rusqlite::Connection::open(&w.net.path).unwrap();
    let id = zaun_community_protocol::b64::decode(id).unwrap();
    db.query_row(
        "SELECT state FROM interactions WHERE interaction_id = ?1",
        [id],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn an_external_bots_silent_command_is_deferred_privately_at_two_and_a_half_seconds() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let id = w.invoke(1, &cmd, json!([]));
    w.net.advance(2_400);
    w.pull();
    assert!(w.last(1, "interaction.message").is_none(), "too early");
    assert_eq!(state(&w, &id), "waiting");

    // The timer pass runs once a second: the deferral lands between 2.5 s and 3.5 s, before
    // the 3 s timeout is looked at.
    w.net.advance(1_000);
    w.pull();
    let loading = w
        .last(1, "interaction.message")
        .expect("the invoker sees the bot thinking");
    assert_eq!(loading["body"]["op"], "created");
    assert_eq!(loading["body"]["message"]["flags"], 64 | 128);
    assert_eq!(loading["body"]["message"]["content"], "");
    assert_eq!(
        loading["body"]["message"]["author_id"],
        json!(w.fx.members[0].member.unwrap())
    );
    assert_eq!(state(&w, &id), "deferred");
    // Nothing reached the channel, and nothing fails at 3 s.
    assert!(w.last(1, "message.created").is_none());
    w.net.advance(1_000);
    w.pull();
    assert!(w.last(1, "interaction.failed").is_none());

    // The bot's own response is late; it edits the deferred message instead.
    assert_eq!(
        err(&w.respond(&id, 4, json!({"content": "pong"}))),
        "CONFLICT"
    );
    ok(&w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "pong", "flags": 64}),
    ));
    w.pull();
    let edited = w.last(1, "interaction.message").unwrap();
    assert_eq!(edited["body"]["message"]["content"], "pong");
}

#[test]
fn an_external_bots_silent_component_click_is_deferred_without_a_word() {
    let mut w = World::new();
    let buttons = json!([{"type": 1, "components": [
        {"type": 2, "style": 1, "label": "Yes", "custom_id": "yes"}]}]);
    let poll = ok(&w.call(
        0,
        "message.send",
        json!({"content": "Vote", "components": buttons}),
    ))["message_id"]
        .clone();
    let click = json!({"type": 3, "data": {"message_id": poll, "custom_id": "yes"}});
    let id = ok(&w.call(1, "interaction.create", click))["interaction_id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pull();
    w.net.advance(2_600);
    w.pull();
    assert_eq!(state(&w, &id), "deferred");
    assert!(w.last(1, "interaction.message").is_none());
    assert!(w.last(1, "interaction.failed").is_none());
    // The click's message is the original the bot may now edit.
    ok(&w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "Voted"}),
    ));
}

#[test]
fn a_hosted_bots_interaction_is_left_to_its_runtime_and_times_out() {
    let mut w = World::new();
    let db = rusqlite::Connection::open(&w.net.path).unwrap();
    // A hosted bot's row names its package; none is needed here.
    db.execute_batch(
        "PRAGMA foreign_keys = OFF; \
         UPDATE bots SET kind = 'hosted', package_sha3 = randomblob(32);",
    )
    .unwrap();
    let cmd = ping(&mut w);
    let id = w.invoke(1, &cmd, json!([]));
    w.net.advance(2_600);
    w.pull();
    assert_eq!(state(&w, &id), "waiting");
    assert!(w.last(1, "interaction.message").is_none());
    w.net.advance(1_000);
    w.pull();
    let failed = w.last(1, "interaction.failed").expect("timed out");
    assert_eq!(failed["body"]["reason"], "timeout");
}
