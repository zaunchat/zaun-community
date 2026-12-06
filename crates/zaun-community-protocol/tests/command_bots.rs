//! Bots, application commands, interactions and components (specification §8.13, §8.14).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::{
    Capabilities, Component, Grants, Manifest, check_message_components, check_modal,
};
use zaun_community_protocol::command::{BodyError, Command, Validate};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn parse(name: &str, body: Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn components(v: Value) -> Vec<Component> {
    serde_json::from_value(v).unwrap()
}

fn button(id: &str) -> Value {
    json!({"type": 2, "style": 1, "label": "Go", "custom_id": id})
}

#[test]
fn components_round_trip_with_numeric_types() {
    let v = json!([{"type": 1, "components": [button("a"), {"type": 2, "style": 5, "label": "Docs", "url": "https://example.org"}]}]);
    let parsed = components(v.clone());
    assert_eq!(serde_json::to_value(&parsed).unwrap(), v);
    assert!(serde_json::from_value::<Vec<Component>>(json!([{"type": 99}])).is_err());
    assert!(
        serde_json::from_value::<Vec<Component>>(
            json!([{"type": 2, "style": 6, "label": "x", "custom_id": "p"}])
        )
        .is_err()
    );
}

#[test]
fn action_rows_hold_five_buttons_or_one_select() {
    let six: Vec<Value> = (0..6).map(|i| button(&format!("b{i}"))).collect();
    assert!(
        check_message_components(&components(json!([{"type": 1, "components": six}])), false)
            .is_err()
    );
    let select = json!({"type": 3, "custom_id": "s", "options": [{"label": "A", "value": "a"}]});
    let mixed = json!([{"type": 1, "components": [select.clone(), button("b")]}]);
    assert!(check_message_components(&components(mixed), false).is_err());
    let one = json!([{"type": 1, "components": [select]}]);
    assert!(check_message_components(&components(one), false).is_ok());
}

#[test]
fn layout_kinds_need_components_v2() {
    let text = json!([{"type": 10, "content": "hello"}]);
    assert!(check_message_components(&components(text.clone()), false).is_err());
    assert!(check_message_components(&components(text), true).is_ok());
    let boxed = json!([{"type": 17, "accent_color": 255, "components": [
        {"type": 9, "components": [{"type": 10, "content": "x"}], "accessory": button("b")},
        {"type": 14, "spacing": 2}
    ]}]);
    assert!(check_message_components(&components(boxed), true).is_ok());
    let nested = json!([{"type": 17, "components": [{"type": 17, "components": []}]}]);
    assert!(check_message_components(&components(nested), true).is_err());
}

#[test]
fn component_rules() {
    let dup = json!([{"type": 1, "components": [button("a"), button("a")]}]);
    assert!(check_message_components(&components(dup), false).is_err());
    let http = json!([{"type": 1, "components": [{"type": 2, "style": 5, "label": "x", "url": "http://e.org"}]}]);
    assert!(check_message_components(&components(http), false).is_err());
    let long = "x".repeat(2_500);
    let texts = json!([{"type": 10, "content": long}, {"type": 10, "content": long}]);
    assert!(check_message_components(&components(texts), true).is_err());
    let required = json!([{"type": 1, "components": [{"type": 3, "custom_id": "s", "required": true,
        "options": [{"label": "A", "value": "a"}]}]}]);
    assert!(check_message_components(&components(required), false).is_err());
}

#[test]
fn modals_hold_labels_and_text() {
    let ok = components(json!([
        {"type": 10, "content": "Tell us"},
        {"type": 18, "label": "Feedback", "component": {"type": 4, "custom_id": "f", "style": 2, "max_length": 1000}},
        {"type": 18, "label": "Rating", "component": {"type": 21, "custom_id": "r", "options": [
            {"label": "Good", "value": "g"}, {"label": "Bad", "value": "b"}]}}
    ]));
    assert!(check_modal("fb", "Feedback", &ok).is_ok());
    let bare = components(json!([{"type": 4, "custom_id": "f", "style": 1}]));
    assert!(check_modal("fb", "Feedback", &bare).is_err());
    assert!(check_modal("fb", &"t".repeat(46), &ok).is_err());
    assert!(check_modal("fb", "Empty", &[]).is_err());
}

#[test]
fn application_commands() {
    let set = |c: Value| parse("command.set", json!({"commands": [c]}));
    assert!(set(json!({"name": "ping", "description": "Ping"})).is_ok());
    assert!(set(json!({"name": "Ping", "description": "Ping"})).is_err());
    assert!(set(json!({"name": "ping", "description": ""})).is_err());
    assert!(set(json!({"type": 2, "name": "Show Profile"})).is_ok());
    assert!(set(json!({"type": 2, "name": "Show Profile", "description": "x"})).is_err());
    let opt = |name: &str, required: bool| json!({"type": 3, "name": name, "description": "d", "required": required});
    assert!(
        set(json!({"name": "a", "description": "d", "options": [opt("x", false), opt("y", true)]}))
            .is_err()
    );
    let auto = json!({"type": 3, "name": "q", "description": "d", "autocomplete": true, "choices": [{"name": "a", "value": "a"}]});
    assert!(set(json!({"name": "a", "description": "d", "options": [auto]})).is_err());
    let group = json!({"type": 2, "name": "g", "description": "d", "options": [
        {"type": 1, "name": "s", "description": "d", "options": [opt("x", true)]}]});
    assert!(set(json!({"name": "a", "description": "d", "options": [group]})).is_ok());
    let wrong_choice = json!({"type": 4, "name": "n", "description": "d", "choices": [{"name": "a", "value": 1.5}]});
    assert!(set(json!({"name": "a", "description": "d", "options": [wrong_choice]})).is_err());
    let many: Vec<Value> = (0..101)
        .map(|i| json!({"name": format!("c{i}"), "description": "d"}))
        .collect();
    assert!(parse("command.set", json!({"commands": many})).is_err());
    assert!(set(json!({"command_id": A, "name": "ping", "description": "Ping"})).is_err());
}

/// Groups nest one level, subcommands and groups carry no value fields, and choices'
/// localized names are checked (audit M10).
#[test]
fn subcommand_rules_and_localized_choices() {
    let set = |c: Value| parse("command.set", json!({"commands": [c]}));
    let value = json!({"type": 3, "name": "x", "description": "d"});
    let sub =
        |options: Value| json!({"type": 1, "name": "s", "description": "d", "options": options});
    let cmd = |options: Value| json!({"name": "a", "description": "d", "options": options});
    assert!(set(cmd(json!([sub(json!([value.clone()]))]))).is_ok());
    // A subcommand in a subcommand (no group between) is too deep.
    assert!(set(cmd(json!([sub(json!([sub(json!([]))]))]))).is_err());
    // A group in a group.
    let group =
        |options: Value| json!({"type": 2, "name": "g", "description": "d", "options": options});
    assert!(set(cmd(json!([group(json!([group(json!([sub(json!([]))]))]))]))).is_err());
    // Value fields on a subcommand or group.
    for extra in [
        json!({"choices": [{"name": "a", "value": "a"}]}),
        json!({"autocomplete": true}),
        json!({"min_value": 1}),
        json!({"max_length": 5}),
        json!({"channel_types": [{"t": "text"}]}),
    ] {
        let mut s = sub(json!([]));
        s.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(set(cmd(json!([s]))).is_err(), "{extra}");
    }
    // A choice's localized names follow the choice name's rules.
    let long = "x".repeat(101);
    let choice = |loc: Value| {
        json!({"type": 3, "name": "c", "description": "d",
        "choices": [{"name": "a", "value": "a", "name_localizations": loc}]})
    };
    assert!(set(cmd(json!([choice(json!({"de": "b"}))]))).is_ok());
    assert!(set(cmd(json!([choice(json!({"de": long}))]))).is_err());
    assert!(set(cmd(json!([choice(json!({"not a tag": "b"}))]))).is_err());
}

/// Option names and submitted values are not repeated, and autocomplete choices hold valid
/// values (audit M10).
#[test]
fn repeated_options_values_and_bad_autocomplete_choices_are_refused() {
    let create = |t: u8, data: Value| parse("interaction.create", json!({"type": t, "data": data}));
    let opt = json!({"name": "q", "type": 3, "value": "ab"});
    assert!(create(2, json!({"command_id": A, "options": [opt.clone()]})).is_ok());
    assert!(create(2, json!({"command_id": A, "options": [opt.clone(), opt]})).is_err());
    let field = |values: Value| {
        json!({"modal_id": A, "custom_id": "m",
        "components": [{"custom_id": "f", "values": values}]})
    };
    assert!(create(5, field(json!(["a", "b"]))).is_ok());
    assert!(create(5, field(json!(["a", "a"]))).is_err());
    let respond = |choices: Value| {
        parse(
            "interaction.respond",
            json!({"interaction_id": A, "type": 8, "data": {"choices": choices}}),
        )
    };
    assert!(respond(json!([{"name": "a", "value": "x"}])).is_ok());
    assert!(respond(json!([{"name": "a", "value": "x".repeat(101)}])).is_err());
    assert!(respond(json!([{"name": "a", "value": 1e300}])).is_err());
    assert!(
        respond(json!([{"name": "a", "value": 1, "name_localizations": {"de": "x".repeat(101)}}]))
            .is_err()
    );
}

#[test]
fn interactions() {
    let create = |t: u8, data: Value| parse("interaction.create", json!({"type": t, "data": data}));
    let focused = json!({"command_id": A, "options": [{"name": "q", "type": 3, "value": "ab", "focused": true}]});
    assert!(create(4, focused.clone()).is_ok());
    assert!(create(2, focused).is_err());
    assert!(create(4, json!({"command_id": A})).is_err());
    assert!(create(3, json!({"message_id": A, "custom_id": "b"})).is_ok());
    assert!(create(5, json!({"modal_id": A, "custom_id": "m", "components": [{"custom_id": "f", "value": "hi"}]})).is_ok());
    assert!(create(3, json!({"command_id": A})).is_err());
    let respond = |t: u8, data: Value| {
        parse(
            "interaction.respond",
            json!({"interaction_id": A, "type": t, "data": data}),
        )
    };
    assert!(respond(5, json!({"flags": 64})).is_ok());
    assert!(respond(5, json!({"flags": 4})).is_err());
    assert!(respond(4, json!({})).is_err());
    assert!(respond(4, json!({"content": "pong", "flags": 128})).is_err());
    let choices: Vec<Value> = (0..26)
        .map(|i| json!({"name": format!("{i}"), "value": i}))
        .collect();
    assert!(respond(8, json!({"choices": choices})).is_err());
    assert!(
        respond(
            9,
            json!({"custom_id": "m", "title": "T", "components": [
        {"type": 18, "label": "L", "component": {"type": 4, "custom_id": "t", "style": 1}}]})
        )
        .is_ok()
    );
    assert!(
        parse(
            "interaction.respond",
            json!({"interaction_id": A, "type": 6})
        )
        .is_ok()
    );
}

#[test]
fn bot_messages() {
    let send = |b: Value| parse("message.send", b);
    assert!(
        send(json!({"content": "", "components": [{"type": 1, "components": [button("a")]}]}))
            .is_ok()
    );
    assert!(send(json!({"content": "hi", "flags": 64})).is_err());
    assert!(
        send(
            json!({"content": "hi", "flags": 32768, "components": [{"type": 10, "content": "x"}]})
        )
        .is_err()
    );
    assert!(
        send(json!({"content": "", "flags": 32768, "components": [{"type": 10, "content": "x"}]}))
            .is_ok()
    );
    let thumb = json!([{"type": 9, "components": [{"type": 10, "content": "x"}], "accessory": {"type": 11, "media": A}}]);
    assert!(send(json!({"content": "", "flags": 32768, "components": thumb})).is_err());
    assert!(
        send(json!({"content": "", "flags": 32768, "components": thumb, "attachments": [A]}))
            .is_ok()
    );
}

#[test]
fn manifests_and_grants() {
    let manifest: Manifest = serde_json::from_value(json!({"app_id": "org.example.ping", "version": "1.0.0",
        "name": "Ping", "permissions": "65536", "capabilities": {"network": ["api.example.org"], "storage_bytes": 1024}})).unwrap();
    assert!(manifest.validate().is_ok());
    let mut bad = manifest.clone();
    bad.capabilities.network = vec!["127.0.0.1".into()];
    assert!(bad.validate().is_err());
    bad = manifest.clone();
    bad.app_id = "Ping".into();
    assert!(bad.validate().is_err());
    let request = manifest.request();
    let narrower = Grants {
        permissions: P::SEND_MESSAGES,
        capabilities: Capabilities::default(),
    };
    assert!(narrower.within(&request));
    assert!(!request.within(&narrower));
    assert_eq!(request.intersect(&narrower), narrower);
    assert!(parse("bot.grant", json!({"bot_id": A})).is_err());
    assert!(
        parse(
            "bot.install",
            json!({"package": A, "grants": {"permissions": "9223372036854775808"}})
        )
        .is_err()
    );
}
