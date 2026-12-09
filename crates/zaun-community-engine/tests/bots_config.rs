//! Bot settings (zaun:bot 0.2.0 `[config]`, `bot.configure`): declared in the manifest, set by
//! the owner, delivered to the bot, never shown as values to members or the audit log.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{bot_id, dev_policy, install, net, package, upload};
use serde_json::{Value, json};
use support::{code, community, ok};
use zaun_community_engine::bot_policy::BotEffect;
use zaun_community_engine::transport::Control;

fn manifest(version: &str, config: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"app_id": "org.example.music", "version": version,
        "name": "Music", "permissions": "1", "config": config}))
    .unwrap()
}

fn effects(net: &support::Net) -> Vec<(String, Vec<(String, String)>)> {
    net.transport
        .controls
        .iter()
        .filter_map(|c| match c {
            Control::Bot(BotEffect::Load(l)) => Some(("load".to_owned(), l.config.0.clone())),
            Control::Bot(BotEffect::Config { config, .. }) => {
                Some(("config".to_owned(), config.0.clone()))
            }
            _ => None,
        })
        .collect()
}

fn pair(k: &str, v: &str) -> (String, String) {
    (k.to_owned(), v.to_owned())
}

#[test]
fn owners_set_declared_settings_and_the_bot_gets_them() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "cfg", 1);
    let config = json!({
        "media_server": {"description": "Where songs are resolved", "default": "http://127.0.0.1:8787"},
        "token": {"description": "API token", "secret": true},
        "greeting": {"description": "Optional greeting"}
    });
    let p = package(
        "org.example.music",
        "1.0.0",
        None,
        &manifest("1.0.0", config),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &p,
        json!({}),
    ));
    // Loaded with the defaults; keys with no value and no default are left out.
    assert_eq!(
        effects(&net),
        [(
            "load".to_owned(),
            vec![pair("media_server", "http://127.0.0.1:8787")]
        )]
    );
    assert_eq!(card["config"]["token"]["secret"], true);

    net.transport.controls.clear();
    let set = json!({"bot_id": card["bot_id"], "set": {"token": "s3cret", "greeting": "hi"}});
    let answer = ok(&f.owner.call(&mut net, "bot.configure", None, set));
    assert_eq!(answer["values"], json!({"greeting": "hi", "token": "••••"}));
    assert_eq!(
        effects(&net),
        [(
            "config".to_owned(),
            vec![
                pair("greeting", "hi"),
                pair("media_server", "http://127.0.0.1:8787"),
                pair("token", "s3cret")
            ]
        )]
    );
    // Undeclared keys, other members, and values over 4 KiB are refused.
    let bad = json!({"bot_id": card["bot_id"], "set": {"nope": "x"}});
    let refused = f.owner.call(&mut net, "bot.configure", None, bad);
    assert_eq!(refused["error"]["field"], "config.nope", "{refused}");
    let member = json!({"bot_id": card["bot_id"], "set": {"greeting": "x"}});
    assert_eq!(
        code(&f.members[0].call(&mut net, "bot.configure", None, member)),
        "FORBIDDEN"
    );
    let long = json!({"bot_id": card["bot_id"], "set": {"greeting": "x".repeat(4_097)}});
    assert_eq!(
        code(&f.owner.call(&mut net, "bot.configure", None, long)),
        "BAD_REQUEST"
    );
    // Members see the keys, never the values; the audit log names keys only.
    let seen = ok(&f.members[0].call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert!(!seen.to_string().contains("s3cret"));
    let audit = ok(&f
        .owner
        .call(&mut net, "audit.list", None, json!({"limit": 50})));
    assert!(audit.to_string().contains("bot.configure"));
    assert!(!audit.to_string().contains("s3cret"), "{audit}");

    // An update that drops a key drops its value; kept keys keep theirs.
    let config = json!({"media_server": {"description": "Where songs are resolved"},
        "greeting": {"description": "Optional greeting"}});
    let v2 = package(
        "org.example.music",
        "1.1.0",
        None,
        &manifest("1.1.0", config),
    );
    let id = upload(&mut net, &files, &mut f.owner, f.general, &v2);
    net.transport.controls.clear();
    ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(
        effects(&net),
        [("load".to_owned(), vec![pair("greeting", "hi")])]
    );
    let read = json!({"bot_id": card["bot_id"]});
    let values = ok(&f.owner.call(&mut net, "bot.configure", None, read));
    assert_eq!(values["values"], json!({"greeting": "hi"}));
    let _ = bot_id(&card);
}

#[test]
fn secrets_cannot_have_defaults() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "cfg2", 0);
    let config = json!({"token": {"description": "API token", "secret": true, "default": "x"}});
    let p = package(
        "org.example.music",
        "1.0.0",
        None,
        &manifest("1.0.0", config),
    );
    let answer = install(&mut net, &files, &mut f.owner, f.general, &p, json!({}));
    assert_eq!(code(&answer), "BAD_REQUEST", "{answer}");
}

/// The operator's `zaun-host bot config` runs the same body rules as `bot.configure`.
#[test]
fn the_operators_settings_are_checked_like_the_owners() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "cfg-op", 0);
    let config = json!({"greeting": {"description": "Optional greeting"}});
    let p = package(
        "org.example.music",
        "1.0.0",
        None,
        &manifest("1.0.0", config),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &p,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    let body: zaun_community_protocol::command::bot::Configure = serde_json::from_value(
        json!({"bot_id": card["bot_id"], "set": {"greeting": "x".repeat(5_000)}}),
    )
    .unwrap();
    let (answer, _) = net
        .engine
        .operator_bot(c, zaun_community_engine::OperatorBotOp::Configure(body));
    let e = answer.unwrap_err();
    assert_eq!(serde_json::to_value(&e).unwrap()["code"], "BAD_REQUEST");
    let _ = bot_id(&card);
}
