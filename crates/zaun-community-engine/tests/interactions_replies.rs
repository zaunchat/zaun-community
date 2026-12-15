//! Ephemeral and deferred replies, components and modals (specification §8.14).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::{World, err};
use serde_json::{Value, json};
use support::ok;

fn ping(w: &mut World) -> Value {
    w.set_commands(json!([{"name": "ping", "description": "Ping"}]))[0]["command_id"].clone()
}

#[test]
fn ephemeral_replies_reach_only_the_invoker_and_are_not_kept() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let id = w.invoke(1, &cmd, json!([]));
    let resp = ok(&w.respond(&id, 4, json!({"content": "secret", "flags": 64})));
    assert!(resp.get("message_id").is_none());
    let got = w
        .last(1, "interaction.message")
        .expect("the invoker sees it");
    assert_eq!(got["body"]["message"]["content"], "secret");
    assert_eq!(got["channel_id"], json!(w.general()));
    assert!(w.last(2, "interaction.message").is_none());
    let history = ok(&w.call(1, "message.history", json!({"limit": 50})));
    assert!(
        history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["content"] != "secret")
    );
    ok(&w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "changed"}),
    ));
    w.pull();
    assert_eq!(
        w.last(1, "interaction.message").unwrap()["body"]["op"],
        "updated"
    );
    let with_file = json!({"interaction_id": id, "content": "x", "flags": 64, "attachments": [id]});
    assert_eq!(
        err(&w.call(0, "interaction.followup", with_file)),
        "BAD_REQUEST"
    );
}

#[test]
fn a_deferred_reply_loads_until_edited() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let id = w.invoke(1, &cmd, json!([]));
    let mid = ok(&w.respond(&id, 5, Value::Null))["message_id"].clone();
    let loading = w.last(1, "message.created").unwrap();
    assert_eq!(loading["body"]["flags"], 128);
    w.net.advance(5_000);
    let invoker = loading["body"]["interaction_metadata"]["member_id"].clone();
    let mentions = json!({"everyone": false, "members": [invoker], "roles": []});
    ok(&w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "pong", "mentions": mentions}),
    ));
    w.pull();
    let updated = w.last(1, "message.updated").unwrap();
    assert_eq!(updated["body"]["message_id"], mid);
    assert_eq!(updated["body"]["flags"], 0);
    assert_eq!(updated["body"]["mentions"], mentions);
    ok(&w.call(
        0,
        "interaction.followup",
        json!({"interaction_id": id, "content": "more"}),
    ));
    ok(&w.call(
        0,
        "interaction.original.delete",
        json!({"interaction_id": id}),
    ));
}

fn buttons(disabled: bool) -> Value {
    json!([{"type": 1, "components": [
        {"type": 2, "style": 1, "label": "Yes", "custom_id": "yes"},
        {"type": 2, "style": 4, "label": "No", "custom_id": "no", "disabled": disabled}
    ]}])
}

fn click(w: &mut World, message: &Value, id: &str) -> Value {
    w.call(
        1,
        "interaction.create",
        json!({"type": 3, "data": {"message_id": message, "custom_id": id}}),
    )
}

#[test]
fn components_belong_to_bots_and_send_interactions() {
    let mut w = World::new();
    let by_person = w.call(
        1,
        "message.send",
        json!({"content": "", "components": buttons(false)}),
    );
    assert_eq!(err(&by_person), "BAD_REQUEST");
    let mine = ok(&w.call(1, "message.send", json!({"content": "plain"})))["message_id"].clone();
    assert_eq!(err(&click(&mut w, &mine, "yes")), "BAD_REQUEST");
    let poll = ok(&w.call(
        0,
        "message.send",
        json!({"content": "Vote", "components": buttons(true)}),
    ))["message_id"]
        .clone();
    let history = ok(&w.call(1, "message.history", json!({"limit": 50})));
    assert!(
        history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["components"].is_array())
    );
    assert_eq!(err(&click(&mut w, &poll, "no")), "BAD_REQUEST");
    assert_eq!(err(&click(&mut w, &poll, "maybe")), "BAD_REQUEST");
    let id = ok(&click(&mut w, &poll, "yes"))["interaction_id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pull();
    let got = w.last(0, "interaction.created").unwrap();
    assert_eq!(got["body"]["data"]["custom_id"], "yes");
    assert_eq!(got["body"]["message"]["message_id"], poll);
    ok(&w.respond(
        &id,
        7,
        json!({"content": "Vote (1 yes)", "components": buttons(true)}),
    ));
    assert_eq!(
        w.last(1, "message.updated").unwrap()["body"]["content"],
        "Vote (1 yes)"
    );
}

fn modal() -> Value {
    json!({"custom_id": "fb", "title": "Feedback", "components": [
        {"type": 18, "label": "Text", "component": {"type": 4, "custom_id": "text", "style": 2, "max_length": 20}},
        {"type": 18, "label": "Ok?", "component": {"type": 23, "custom_id": "ok"}}
    ]})
}

#[test]
fn a_modal_is_shown_then_submitted_once() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let opener = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(&opener, 9, modal()));
    let shown = w
        .last(1, "interaction.modal")
        .expect("the invoker sees the modal");
    assert_eq!(shown["body"]["title"], "Feedback");
    let submit = |w: &mut World, components: Value| {
        let data = json!({"modal_id": opener, "custom_id": "fb", "components": components});
        w.call(1, "interaction.create", json!({"type": 5, "data": data}))
    };
    assert_eq!(err(&submit(&mut w, json!([]))), "BAD_REQUEST");
    assert_eq!(
        err(&submit(
            &mut w,
            json!([{"custom_id": "text", "value": "x".repeat(21)}])
        )),
        "BAD_REQUEST"
    );
    let good =
        json!([{"custom_id": "text", "value": "great"}, {"custom_id": "ok", "value": "true"}]);
    let id = ok(&submit(&mut w, good.clone()))["interaction_id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pull();
    let got = w.last(0, "interaction.created").unwrap();
    assert_eq!(got["body"]["type"], 5);
    assert_eq!(got["body"]["data"]["components"][0]["value"], "great");
    ok(&w.respond(&id, 4, json!({"content": "thanks", "flags": 64})));
    assert_eq!(err(&submit(&mut w, good)), "CONFLICT");
}

#[test]
fn components_on_an_ephemeral_reply_work_for_its_invoker() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let id = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(
        &id,
        4,
        json!({"content": "Pick", "flags": 64, "components": buttons(false)}),
    ));
    let shown = w.last(1, "interaction.message").unwrap();
    let message = shown["body"]["message"]["message_id"].clone();
    // Nobody else can use it.
    let other = w.call(
        2,
        "interaction.create",
        json!({"type": 3, "data": {"message_id": message, "custom_id": "yes"}}),
    );
    assert_eq!(err(&other), "NOT_FOUND");
    let click_id = ok(&click(&mut w, &message, "yes"))["interaction_id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pull();
    let got = w.last(0, "interaction.created").unwrap();
    assert_eq!(got["body"]["message"]["message_id"], message);
    assert_eq!(got["body"]["message"]["content"], "Pick");
    // UPDATE_MESSAGE edits the ephemeral reply, under its own interaction.
    ok(&w.respond(
        &click_id,
        7,
        json!({"content": "Picked yes", "components": []}),
    ));
    let updated = w.last(1, "interaction.message").unwrap();
    assert_eq!(updated["body"]["op"], "updated");
    assert_eq!(updated["body"]["interaction_id"], json!(id));
    assert_eq!(updated["body"]["message"]["content"], "Picked yes");
    // After the original interaction's 15 minutes, the reply is gone.
    w.net.advance(16 * 60_000);
    assert_eq!(err(&click(&mut w, &message, "yes")), "NOT_FOUND");
}

#[test]
fn an_original_edit_cannot_change_ephemeral() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    // A deferred ephemeral reply stays ephemeral: an edit without EPHEMERAL is refused,
    // and nothing reaches the channel.
    let id = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(&id, 5, json!({"flags": 64})));
    let public = w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "secret", "flags": 4}),
    );
    assert_eq!(err(&public), "BAD_REQUEST");
    assert_eq!(public["error"]["field"], "flags");
    w.pull();
    assert!(w.last(2, "message.created").is_none());
    assert!(w.last(2, "message.updated").is_none());
    ok(&w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "secret", "flags": 64}),
    ));
    // A channel reply cannot become ephemeral.
    let id = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(&id, 5, Value::Null));
    let private = w.call(
        0,
        "interaction.original.edit",
        json!({"interaction_id": id, "content": "x", "flags": 64}),
    );
    assert_eq!(err(&private), "BAD_REQUEST");
    assert_eq!(private["error"]["field"], "flags");
}

/// Ephemeral replies and their edits run the checks channel replies run (audit A17): the
/// V2 layout, component kinds, pictures (none: an ephemeral message has no attachments),
/// `EMBED_LINKS` and honoured mentions.
#[test]
fn ephemeral_replies_and_edits_are_checked_like_channel_ones() {
    let mut w = World::new();
    let cmd = ping(&mut w);
    let edit = |w: &mut World, id: &str, body: Value| {
        let mut b = body;
        b["interaction_id"] = json!(id);
        w.call(0, "interaction.original.edit", b)
    };
    let id = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(&id, 4, json!({"content": "plain", "flags": 64})));
    // A V2 component in a message without the V2 layout.
    let v2_part = json!({"components": [{"type": 10, "content": "hi"}]});
    assert_eq!(err(&edit(&mut w, &id, v2_part)), "BAD_REQUEST");
    // A picture an ephemeral message cannot hold.
    let picture = json!({"embeds": [{"title": "t", "image": w.general()}]});
    assert_eq!(err(&edit(&mut w, &id, picture)), "BAD_REQUEST");

    let id = w.invoke(1, &cmd, json!([]));
    let layout = json!({"components": [{"type": 10, "content": "v2"}], "flags": 64 | 32_768});
    ok(&w.respond(&id, 4, layout));
    // A V2 message never gets content.
    assert_eq!(
        err(&edit(&mut w, &id, json!({"content": "x"}))),
        "BAD_REQUEST"
    );

    // Without EMBED_LINKS for the bot, no embeds, in a reply or an edit.
    let everyone = zaun_community_protocol::ids::RoleId::EVERYONE;
    let deny = json!({"set": [{"target": {"t": "role", "c": everyone},
        "allow": "0", "deny": (1u64 << 20).to_string()}], "remove": []});
    ok(&w.call(2, "channel.permissions.update", deny));
    let id = w.invoke(1, &cmd, json!([]));
    let embed = json!({"content": "", "embeds": [{"title": "t"}], "flags": 64});
    assert_eq!(err(&w.respond(&id, 4, embed)), "FORBIDDEN");
    let link = json!({"content": "see https://example.org", "flags": 64});
    assert_eq!(err(&w.respond(&id, 4, link)), "FORBIDDEN");
    ok(&w.respond(&id, 4, json!({"content": "ok", "flags": 64})));
    let embed = json!({"embeds": [{"title": "t"}]});
    assert_eq!(err(&edit(&mut w, &id, embed)), "FORBIDDEN");

    // Mentions are honoured as in the channel: no @everyone without MENTION_EVERYONE.
    let id = w.invoke(1, &cmd, json!([]));
    let loud = json!({"content": "hey", "flags": 64,
        "mentions": {"everyone": true, "members": [], "roles": []}});
    ok(&w.respond(&id, 4, loud));
    let shown = w.last(1, "interaction.message").unwrap();
    assert_eq!(
        shown["body"]["message"]["mentions"]["everyone"], false,
        "{shown}"
    );
}

/// The host numbers components without an `id`, and the bot's modal submission comes from
/// the modal it opened: each input's type and id, never ones the invoker made up (audit M11).
#[test]
fn components_get_ids_and_submissions_follow_the_modal() {
    let mut w = World::new();
    let posted = ok(&w.call(
        0,
        "message.send",
        json!({"content": "Vote", "components": buttons(false)}),
    ))["message_id"]
        .clone();
    w.pull();
    let created = w
        .last(1, "message.created")
        .filter(|m| m["body"]["message_id"] == posted)
        .unwrap();
    let row = &created["body"]["components"][0];
    assert_eq!(row["id"], 1);
    assert_eq!(row["components"][0]["id"], 2);
    assert_eq!(row["components"][1]["id"], 3);

    let cmd = ping(&mut w);
    let opener = w.invoke(1, &cmd, json!([]));
    ok(&w.respond(&opener, 9, modal()));
    let shown = w.last(1, "interaction.modal").unwrap();
    let label = &shown["body"]["components"][0];
    assert_eq!(label["id"], 1);
    assert_eq!(label["component"]["id"], 2);
    let data = json!({"modal_id": opener, "custom_id": "fb", "components": [
        {"custom_id": "ok", "value": "true", "id": 77},
        {"custom_id": "text", "value": "great", "id": 99}
    ]});
    ok(&w.call(1, "interaction.create", json!({"type": 5, "data": data})));
    w.pull();
    let got = w.last(0, "interaction.created").unwrap();
    let list = &got["body"]["data"]["components"];
    assert_eq!(list[0]["custom_id"], "text");
    assert_eq!(list[0]["type"], 4);
    assert_eq!(list[0]["id"], 2);
    assert_eq!(list[0]["value"], "great");
    assert_eq!(list[1]["custom_id"], "ok");
    assert_eq!(list[1]["type"], 23);
    assert_eq!(list[1]["id"], 4);
}

#[test]
fn answers_carry_the_options_the_invoker_gave_for_everyone() {
    let mut w = World::new();
    let cmd = w.set_commands(
        json!([{"name": "music", "description": "Music", "options": [
            {"name": "play", "description": "Play", "type": 1, "options": [
                {"name": "song", "description": "Song", "type": 3, "required": true},
                {"name": "times", "description": "Times", "type": 4}
            ]}
        ]}]),
    )[0]["command_id"]
        .clone();
    let given = json!([{"name": "play", "type": 1, "options": [
        {"name": "song", "type": 3, "value": "lofi beats"},
        {"name": "times", "type": 4, "value": 2}
    ]}]);
    let id = w.invoke(1, &cmd, given.clone());
    // Numbers are JSON numbers as the bot gets them (an integer may read `2.0`).
    let mut given = given;
    given[0]["options"][1]["value"] = json!(2.0);
    ok(&w.respond(&id, 4, json!({"content": "Playing"})));
    w.pull();
    w.call(2, "sync.ack", json!({}));
    let seen = |w: &World, who: usize| w.last(who, "message.created").unwrap()["body"].clone();
    for who in [1, 2] {
        let m = seen(&w, who);
        assert_eq!(m["interaction_metadata"]["name"], "music");
        assert_eq!(m["interaction_metadata"]["options"], given, "{m}");
    }
    // Follow-ups carry them too.
    ok(&w.call(
        0,
        "interaction.followup",
        json!({"interaction_id": id, "content": "next"}),
    ));
    w.pull();
    assert_eq!(seen(&w, 1)["interaction_metadata"]["options"], given);
    // A command without options, or with options over 2 KiB of JSON, has none.
    let long = "x".repeat(2_100);
    let id = w.invoke(
        1,
        &cmd,
        json!([{"name": "play", "type": 1, "options": [{"name": "song", "type": 3, "value": long}]}]),
    );
    ok(&w.respond(&id, 4, json!({"content": "Long"})));
    w.pull();
    let m = seen(&w, 1);
    assert_eq!(m["content"], "Long");
    assert!(m["interaction_metadata"].get("options").is_none(), "{m}");
}
