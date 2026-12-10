//! Bot management (specification §8.13): who may install and grant, the operator's ceiling,
//! signatures, updates, managed roles, removal and the hosted bot's local connection.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{bot_id, connect_bot, dev_policy, install, manifest, net, package, upload};
use serde_json::{Value, json};
use support::{code, community, ok};
use zaun_community_engine::OperatorBotOp;
use zaun_community_engine::bot_policy::{BotEffect, BotPolicy};
use zaun_community_engine::transport::Control;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::crypto::SecretKey;

const SEND: u64 = 1 << 16 | 1;

fn loads(net: &support::Net) -> usize {
    net.transport
        .controls
        .iter()
        .filter(|c| matches!(c, Control::Bot(BotEffect::Load(_))))
        .count()
}

#[test]
fn only_the_owner_installs_even_against_administrators() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 1);
    let admin = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "admin",
        "permissions": P::ADMINISTRATOR.bits().to_string()}),
    ));
    let member = f.members[0].member.unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": member,
        "add": [admin["role_id"]], "remove": []}),
    ));
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", SEND, json!({})),
    );
    let (ch, m) = (f.general, &mut f.members[0]);
    assert_eq!(
        code(&install(&mut net, &files, m, ch, &pkg, json!({}))),
        "FORBIDDEN"
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    assert_eq!(card["state"], "enabled");
    assert_eq!(card["signed"], false);
    assert_eq!(card["permissions"], SEND.to_string());
    assert_eq!(loads(&net), 1);
    let again = package(
        "org.example.ping",
        "1.0.1",
        None,
        &manifest("org.example.ping", "1.0.1", SEND, json!({})),
    );
    assert_eq!(
        code(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &again,
            json!({})
        )),
        "CONFLICT"
    );
    let grant = f.members[0].call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "permissions": "1"}),
    );
    assert_eq!(code(&grant), "FORBIDDEN");
}

#[test]
fn signatures_and_the_ceiling() {
    let strict = BotPolicy {
        ceiling: zaun_community_protocol::command::object::Grants {
            permissions: P::VIEW_CHANNEL | P::SEND_MESSAGES,
            ..BotPolicy::default().ceiling
        },
        ..BotPolicy::default()
    };
    let (mut net, files) = net(strict);
    let mut f = community(&mut net, "bots", 0);
    let ch = f.general;
    let unsigned = package(
        "org.example.a",
        "1.0.0",
        None,
        &manifest("org.example.a", "1.0.0", SEND, json!({})),
    );
    assert_eq!(
        code(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &unsigned,
            json!({})
        )),
        "INVALID_SIGNATURE"
    );
    let key = SecretKey::generate().unwrap();
    let greedy = package(
        "org.example.b",
        "1.0.0",
        Some(&key),
        &manifest("org.example.b", "1.0.0", P::BAN_MEMBERS.bits(), json!({})),
    );
    // Grants chosen beyond the ceiling are refused; the defaults stay within it.
    let chosen = json!({"grants": {"permissions": P::BAN_MEMBERS.bits().to_string()}});
    let resp = install(&mut net, &files, &mut f.owner, ch, &greedy, chosen);
    assert_eq!(code(&resp), "FORBIDDEN");
    assert_eq!(resp["error"]["reason"], "ceiling");
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &greedy,
        json!({}),
    ));
    assert_eq!(card["permissions"], "0");
    let net_bot = package(
        "org.example.c",
        "1.0.0",
        Some(&key),
        &manifest(
            "org.example.c",
            "1.0.0",
            SEND,
            json!({"network": ["api.example.org"]}),
        ),
    );
    assert_eq!(
        code(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &net_bot,
            json!({"grants": {"capabilities": {"network": ["api.example.org"]}}})
        )),
        "FORBIDDEN"
    );
    let narrowed = install(&mut net, &files, &mut f.owner, ch, &net_bot, json!({}));
    let card = ok(&narrowed);
    assert_eq!(card["capabilities"]["network"], json!([]));
    assert_eq!(card["signed"], true);
    assert!(card["publisher"].is_string());
}

#[test]
fn updates_need_the_same_publisher_a_higher_version_and_new_grants_wait() {
    let (mut net, files) = net(BotPolicy::default());
    let mut f = community(&mut net, "bots", 0);
    let ch = f.general;
    let (key, other) = (
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
    );
    let app = "org.example.ping";
    let v1 = package(
        app,
        "1.0.0",
        Some(&key),
        &manifest(app, "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    let update = |net: &mut support::Net, owner: &mut support::Client, bytes: &[u8]| -> Value {
        let id = upload(net, &files, owner, ch, bytes);
        owner.call(
            net,
            "bot.update",
            None,
            json!({"bot_id": card["bot_id"], "package": id}),
        )
    };
    let forged = package(
        app,
        "2.0.0",
        Some(&other),
        &manifest(app, "2.0.0", SEND, json!({})),
    );
    assert_eq!(
        update(&mut net, &mut f.owner, &forged)["error"]["reason"],
        "publisher"
    );
    let older = package(
        app,
        "0.9.0",
        Some(&key),
        &manifest(app, "0.9.0", SEND, json!({})),
    );
    assert_eq!(
        update(&mut net, &mut f.owner, &older)["error"]["reason"],
        "stale_revision"
    );
    let same = package(
        app,
        "1.1.0",
        Some(&key),
        &manifest(app, "1.1.0", SEND, json!({})),
    );
    assert_eq!(
        ok(&update(&mut net, &mut f.owner, &same))["version"],
        "1.1.0"
    );
    let wider = package(
        app,
        "2.0.0",
        Some(&key),
        &manifest(app, "2.0.0", SEND, json!({"message_content": true})),
    );
    let pending = ok(&update(&mut net, &mut f.owner, &wider));
    assert_eq!(pending["state"], "pending_approval");
    assert_eq!(pending["version"], "1.1.0");
    assert_eq!(
        pending["requested"]["capabilities"]["message_content"],
        true
    );
    let granted = ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"],
        "capabilities": {"message_content": true}}),
    ));
    assert_eq!(granted["state"], "enabled");
    assert_eq!(granted["version"], "2.0.0");
}

#[test]
fn managed_roles_are_protected_and_removal_cleans_up() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 1);
    let ch = f.general;
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    let roles = ok(&f.owner.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({"part": "roles", "limit": 100}),
    ));
    let managed = roles.to_string();
    assert!(
        managed.contains("managed_by"),
        "the managed role is visible"
    );
    let role_id = find_managed(&roles, &card);
    assert_eq!(
        code(
            &f.owner
                .call(&mut net, "role.delete", None, json!({"role_id": role_id}))
        ),
        "CONFLICT"
    );
    assert_eq!(
        code(&f.owner.call(
            &mut net,
            "role.update",
            None,
            json!({"role_id": role_id, "name": "x"})
        )),
        "CONFLICT"
    );
    let member = f.members[0].member.unwrap();
    assert_eq!(
        code(&f.owner.call(
            &mut net,
            "member.roles.update",
            None,
            json!({"member_id": member, "add": [role_id], "remove": []})
        )),
        "CONFLICT"
    );
    net.transport.controls.clear();
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": card["bot_id"]}),
    ));
    assert!(
        net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::Bot(BotEffect::Unload { .. })))
    );
    assert_eq!(
        ok(&f.owner.call(&mut net, "bot.list", None, json!({})))["bots"],
        json!([])
    );
    let again = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    assert_ne!(again["bot_id"], card["bot_id"]);
}

fn find_managed(v: &Value, card: &Value) -> Value {
    match v {
        Value::Object(o) if o.get("managed_by") == Some(&card["bot_id"]) => o["role_id"].clone(),
        Value::Object(o) => o
            .values()
            .map(|x| find_managed(x, card))
            .find(|x| !x.is_null())
            .unwrap_or(Value::Null),
        Value::Array(a) => a
            .iter()
            .map(|x| find_managed(x, card))
            .find(|x| !x.is_null())
            .unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

#[test]
fn a_hosted_bot_binds_its_local_connection_and_posts() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 1);
    let ch = f.general;
    let pkg = package(
        "org.example.ping",
        "1.0.0",
        None,
        &manifest("org.example.ping", "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    let mut bot = connect_bot(&mut net, &card, c);
    let sent = bot.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "pong"}),
    );
    ok(&sent);
    f.members[0].pull(&mut net);
    let created = f.members[0].events_of("message.created");
    assert!(
        created
            .iter()
            .any(|e| e["body"]["author_id"] == card["member_id"])
    );
    assert_eq!(net.engine.hosted_bots().len(), 1);
    ok(&f.owner.call(
        &mut net,
        "bot.disable",
        None,
        json!({"bot_id": card["bot_id"]}),
    ));
    assert!(net.engine.hosted_bots().is_empty());
    let mut stranger = support::Client::new("forged");
    stranger.tref =
        zaun_community_engine::transport::TransportRef("bot:AAAAAAAAAAAAAAAAAAAAAA".into());
    net.feed(zaun_community_engine::transport::Inbound::Opened(
        stranger.tref.clone(),
    ));
    assert!(
        net.transport
            .controls
            .iter()
            .any(|x| matches!(x, Control::Close(t) if *t == stranger.tref))
    );
}

#[test]
fn an_operator_install_can_grant_nothing() {
    // `zaun-host bot install --yes` without --grant sends this empty choice.
    let (mut net, _files) = net(dev_policy());
    let f = community(&mut net, "bots", 0);
    let c = f.owner.community.unwrap();
    let pkg = package(
        "org.example.op",
        "1.0.0",
        None,
        &manifest(
            "org.example.op",
            "1.0.0",
            SEND,
            json!({"message_content": true, "timers": true}),
        ),
    );
    let nothing = zaun_community_protocol::command::bot::GrantChoice {
        permissions: Some(P::empty()),
        capabilities: Some(Default::default()),
    };
    let (card, _) = net.engine.operator_bot(
        c,
        OperatorBotOp::Install {
            package: pkg,
            source: None,
            grants: Some(nothing),
            role_position: None,
        },
    );
    let card = card.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(card["permissions"], "0", "{card}");
    assert_ne!(card["capabilities"]["message_content"], true, "{card}");
    assert_ne!(card["capabilities"]["timers"], true, "{card}");
}

#[test]
fn the_operator_installs_within_the_ceiling() {
    let (mut net, _files) = net(dev_policy());
    let f = community(&mut net, "bots", 0);
    let c = f.owner.community.unwrap();
    let pkg = package(
        "org.example.op",
        "1.0.0",
        None,
        &manifest("org.example.op", "1.0.0", SEND, json!({})),
    );
    let (card, effects) = net.engine.operator_bot(
        c,
        OperatorBotOp::Install {
            package: pkg,
            source: None,
            grants: None,
            role_position: None,
        },
    );
    let card = card.unwrap_or_else(|e| panic!("{e:?} {:?}", net.engine.take_diagnostics()));
    assert_eq!(card["installed_by"], Value::Null);
    assert!(
        effects
            .control
            .iter()
            .any(|x| matches!(x, Control::Bot(BotEffect::Load(_))))
    );
    let id = bot_id(&card);
    let (list, _) = net.engine.operator_bot(c, OperatorBotOp::List);
    assert_eq!(list.unwrap()["bots"].as_array().unwrap().len(), 1);
    let crashed = net.engine.bot_crashed(id);
    assert!(
        crashed
            .control
            .iter()
            .any(|x| matches!(x, Control::Bot(BotEffect::Unload { .. })))
    );
    let (info, _) = net.engine.operator_bot(c, OperatorBotOp::Info(id));
    assert_eq!(info.unwrap()["state"], "crashed");
    // The operator's changes are audited with no actor, never as the owner's (§8.13).
    let mut owner = f.owner;
    let log = ok(&owner.call(&mut net, "audit.list", None, json!({"limit": 50})));
    let entries = log["entries"].as_array().unwrap();
    for action in ["bot.install", "bot.crashed"] {
        let e = entries
            .iter()
            .find(|e| e["action"] == action)
            .unwrap_or_else(|| panic!("{action} in {log}"));
        assert_eq!(e["actor_id"], Value::Null, "{e}");
    }
}

#[test]
fn a_host_upgrade_starts_crashed_bots_again() {
    let (mut net, _files) = net(dev_policy());
    let f = community(&mut net, "revive", 0);
    let c = f.owner.community.unwrap();
    // The first start of a host records its version.
    assert!(net.engine.revive_bots_at("1.0.0").send.is_empty());
    let pkg = package(
        "org.example.rv",
        "1.0.0",
        None,
        &manifest("org.example.rv", "1.0.0", SEND, json!({})),
    );
    let install = OperatorBotOp::Install {
        package: pkg,
        source: None,
        grants: None,
        role_position: None,
    };
    let id = bot_id(&net.engine.operator_bot(c, install).0.unwrap());
    let state = |net: &mut support::Net| {
        net.engine
            .operator_bot(c, OperatorBotOp::Info(id))
            .0
            .unwrap()["state"]
            .clone()
    };
    let starts = |net: &mut support::Net| net.engine.hosted_bots().iter().any(|l| l.bot_id == id);
    net.engine.bot_crashed(id);
    assert_eq!(state(&mut net), "crashed");
    // A restart of the same version leaves it stopped.
    net.engine.revive_bots_at("1.0.0");
    assert_eq!(state(&mut net), "crashed");
    assert!(!starts(&mut net));
    // Another version starts it again; `hosted_bots` makes the load, not the revival.
    let fx = net.engine.revive_bots_at("1.1.0");
    assert!(
        !fx.control
            .iter()
            .any(|x| matches!(x, Control::Bot(BotEffect::Load(_))))
    );
    assert_eq!(state(&mut net), "enabled");
    assert!(starts(&mut net));
    // Once per version: a bot that crashes again stays crashed.
    net.engine.bot_crashed(id);
    net.engine.revive_bots_at("1.1.0");
    assert_eq!(state(&mut net), "crashed");
}

#[test]
fn packages_for_a_world_the_host_cannot_run_are_refused() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "worlds", 0);
    let worlds = [
        ("zaun:bot/bot@0.2.0", true),
        ("zaun:bot/bot@0.3.0", true),
        ("zaun:bot/bot@0.4.0", true),
        ("zaun:bot/bot@0.5.0", true),
        ("zaun:bot/bot@0.6.0", true),
        ("zaun:bot/bot@0.7.0", false),
        ("zaun:bot/bot@1.0.0", true),
        ("zaun:bot/bot@1.1.0", true),
        ("zaun:bot/bot@1.2.0", false),
        ("zaun:bot/bot@2.0.0", false),
    ];
    for (i, (world, ok_)) in worlds.into_iter().enumerate() {
        bot_kit::WORLD.with(|w| *w.borrow_mut() = world.to_owned());
        let app = format!("org.example.w{i}");
        let p = package(
            &app,
            "1.0.0",
            None,
            &manifest(&app, "1.0.0", SEND, json!({})),
        );
        let answer = install(&mut net, &files, &mut f.owner, f.general, &p, json!({}));
        if ok_ {
            ok(&answer);
        } else {
            assert_eq!(code(&answer), "BAD_REQUEST", "{world}");
            assert_eq!(answer["error"]["field"], "world", "{answer}");
            // The message says what the package needs and what this host runs (ADR-0021).
            let text = answer["error"]["message"].as_str().unwrap_or_default();
            let runs = "this host runs zaun:bot/bot@0.1.0 to 1.1.0";
            assert_eq!(text, format!("built for {world}; {runs}"), "{answer}");
        }
    }
    bot_kit::WORLD.with(|w| *w.borrow_mut() = "zaun:bot/bot@0.1.0".to_owned());
    // `bot.list` says which worlds the host runs, so a client picks a release before it
    // downloads one.
    let listed = ok(&f.owner.call(&mut net, "bot.list", None, json!({})));
    let worlds: Vec<&str> = listed["worlds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(worlds, zaun_community_protocol::signed::SUPPORTED_WORLDS);
}

#[test]
fn local_network_is_granted_only_within_the_operators_list() {
    let mut policy = dev_policy();
    policy.ceiling.capabilities.local_network = vec!["127.0.0.1:8787".to_owned()];
    let (mut net, files) = net(policy);
    let mut f = community(&mut net, "local", 0);
    let caps = json!({"local_network": ["127.0.0.1:8787", "10.0.0.5:80"]});
    let app = "org.example.music";
    let p = package(app, "1.0.0", None, &manifest(app, "1.0.0", SEND, caps));
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &p,
        json!({}),
    ));
    // The defaults keep what the operator allows; the rest is never granted.
    assert_eq!(
        card["capabilities"]["local_network"],
        json!(["127.0.0.1:8787"])
    );
    // Asking for more than the ceiling explicitly is refused.
    let wide = json!({"bot_id": card["bot_id"],
        "capabilities": {"local_network": ["127.0.0.1:8787", "10.0.0.5:80"]}});
    assert_eq!(
        code(&f.owner.call(&mut net, "bot.grant", None, wide)),
        "FORBIDDEN"
    );
    // A malformed entry is refused at install.
    let bad_app = "org.example.bad";
    let caps = json!({"local_network": ["http://127.0.0.1:8787"]});
    let bad = package(
        bad_app,
        "1.0.0",
        None,
        &manifest(bad_app, "1.0.0", SEND, caps),
    );
    let answer = install(&mut net, &files, &mut f.owner, f.general, &bad, json!({}));
    assert_eq!(code(&answer), "BAD_REQUEST", "{answer}");
    assert_eq!(
        answer["error"]["field"], "manifest.capabilities.local_network",
        "{answer}"
    );
}

#[test]
fn an_update_asking_for_local_addresses_the_host_refuses_still_applies() {
    // The default host allows no local addresses: the music bot installs without them.
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "local2", 0);
    let caps = json!({"local_network": ["127.0.0.1:8787"]});
    let app = "org.example.music";
    let v1 = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", SEND, caps.clone()),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &v1,
        json!({}),
    ));
    assert!(
        card["capabilities"].get("local_network").is_none(),
        "{card}"
    );
    let v2 = package(app, "1.1.0", None, &manifest(app, "1.1.0", SEND, caps));
    let id = upload(&mut net, &files, &mut f.owner, f.general, &v2);
    let updated = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(updated["version"], "1.1.0", "{updated}");
    assert_eq!(updated["state"], "enabled");
}
