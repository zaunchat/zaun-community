//! The operator's ceiling and package checks apply whenever a bot is loaded, not only when it
//! is installed (specification §8.13, audit A8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{bot_id, dev_policy, install, manifest, net, package};
use serde_json::json;
use support::{code, community, ok};
use zaun_community_protocol::crypto::SecretKey;

const SEND: u64 = 1 << 16 | 1;

#[test]
fn a_lowered_ceiling_narrows_installed_bots() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "ceiling", 0);
    let caps = json!({"dms": true, "storage_bytes": 1_048_576});
    let pkg = package(
        "org.example.big",
        "1.0.0",
        None,
        &manifest("org.example.big", "1.0.0", SEND, caps),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    assert_eq!(card["capabilities"]["dms"], true);

    let bots = net.config.bots.as_mut().unwrap();
    bots.ceiling.capabilities.dms = false;
    bots.ceiling.capabilities.storage_bytes = 1_024;
    net.restart();
    f.owner.hello(&mut net, f.owner.community);
    let loads = net.engine.hosted_bots();
    let load = loads.iter().find(|l| l.bot_id == bot_id(&card)).unwrap();
    assert!(!load.grants.capabilities.dms);
    assert_eq!(load.grants.capabilities.storage_bytes, 1_024);
    let seen = ok(&f
        .owner
        .call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert_eq!(seen["capabilities"]["dms"], false);
    assert_eq!(seen["capabilities"]["storage_bytes"], 1_024);
    // Nobody can open a DM with it now.
    let opened = f.owner.call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": card["member_id"]}),
    );
    assert_ne!(opened["ok"], true, "{opened}");
}

#[test]
fn unsigned_bots_stop_when_the_host_stops_allowing_them() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "unsigned", 0);
    let unsigned = package(
        "org.example.dev",
        "1.0.0",
        None,
        &manifest("org.example.dev", "1.0.0", SEND, json!({})),
    );
    let key = SecretKey::generate().unwrap();
    let signed = package(
        "org.example.pub",
        "1.0.0",
        Some(&key),
        &manifest("org.example.pub", "1.0.0", SEND, json!({})),
    );
    let dev = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &unsigned,
        json!({}),
    ));
    let public = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &signed,
        json!({}),
    ));
    net.config.bots.as_mut().unwrap().allow_unsigned = false;
    net.restart();
    f.owner.hello(&mut net, f.owner.community);
    let started: Vec<_> = net.engine.hosted_bots().iter().map(|l| l.bot_id).collect();
    assert_eq!(started, [bot_id(&public)]);
    assert!(!net.engine.take_diagnostics().is_empty());
    // Enabling it again is refused like installing it would be.
    ok(&f.owner.call(
        &mut net,
        "bot.disable",
        None,
        json!({"bot_id": dev["bot_id"]}),
    ));
    let enabled = f.owner.call(
        &mut net,
        "bot.enable",
        None,
        json!({"bot_id": dev["bot_id"]}),
    );
    assert_eq!(code(&enabled), "INVALID_SIGNATURE");
}

#[test]
fn a_package_that_does_not_match_its_bot_does_not_start() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "tampered", 0);
    let c = f.owner.community.unwrap();
    let pkg = package(
        "org.example.small",
        "1.0.0",
        None,
        &manifest("org.example.small", "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let bot = bot_id(&card);
    assert!(net.engine.hosted_bots().iter().any(|l| l.bot_id == bot));
    // The row's manifest no longer is the package's (as a hostile bundle could write it).
    let db = rusqlite::Connection::open(&net.path).unwrap();
    let original: String = db
        .query_row(
            "SELECT manifest FROM bots WHERE bot_id = ?1",
            rusqlite::params![bot.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "UPDATE bots SET manifest = replace(manifest, '\"permissions\"', '\"events\":[\"*\"],\"permissions\"') \
         WHERE community_id = ?1 AND bot_id = ?2",
        rusqlite::params![c.as_bytes(), bot.as_bytes()],
    )
    .unwrap();
    assert!(!net.engine.hosted_bots().iter().any(|l| l.bot_id == bot));
    // The row as it was starts again.
    db.execute(
        "UPDATE bots SET manifest = ?1 WHERE bot_id = ?2",
        rusqlite::params![original, bot.as_bytes()],
    )
    .unwrap();
    assert!(net.engine.hosted_bots().iter().any(|l| l.bot_id == bot));
    // A valid package with the same app, manifest and component that is still not the one
    // the row names (another header): its SHA3-256 differs.
    let m = manifest("org.example.small", "1.0.0", SEND, json!({}));
    let component = b"component of org.example.small 1.0.0".to_vec();
    let header = zaun_community_protocol::signed::BotPackage {
        app_id: "org.example.small".into(),
        version: "1.0.0".into(),
        publisher_key: None,
        world: "zaun:bot/bot@0.1.0".into(),
        manifest_sha3: zaun_community_protocol::crypto::content_hash(&m),
        component_sha3: zaun_community_protocol::crypto::content_hash(&component),
        created_at: 2,
    };
    let other =
        zaun_community_protocol::signed::write_unsigned_package(&header, &m, &component).unwrap();
    db.execute(
        "UPDATE bot_packages SET bytes = ?2 WHERE community_id = ?1",
        rusqlite::params![c.as_bytes(), other],
    )
    .unwrap();
    assert!(!net.engine.hosted_bots().iter().any(|l| l.bot_id == bot));
}

/// An operator's `*.` allow-list entry covers the names under it (audit L7).
#[test]
fn a_wildcard_ceiling_covers_the_names_under_it() {
    let mut policy = dev_policy();
    policy.ceiling.capabilities.network = vec!["*.example.org".to_owned()];
    let (mut net, files) = net(policy);
    let mut f = community(&mut net, "wild", 0);
    let caps = json!({"network": ["api.example.org", "evil.test"]});
    let pkg = package(
        "org.example.web",
        "1.0.0",
        None,
        &manifest("org.example.web", "1.0.0", SEND, caps),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    assert_eq!(card["capabilities"]["network"], json!(["api.example.org"]));
    ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "capabilities": {"network": ["api.example.org"]}}),
    ));
}

/// With bots off the owner still lists, reads and removes bots (audit L7).
#[test]
fn bots_can_be_listed_and_removed_with_bots_off() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "off", 0);
    let pkg = package(
        "org.example.old",
        "1.0.0",
        None,
        &manifest("org.example.old", "1.0.0", SEND, json!({})),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    net.config.bots = None;
    net.restart();
    f.owner.hello(&mut net, f.owner.community);
    let listed = ok(&f.owner.call(&mut net, "bot.list", None, json!({})));
    assert_eq!(listed["bots"].as_array().unwrap().len(), 1);
    ok(&f
        .owner
        .call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    let enable = f.owner.call(
        &mut net,
        "bot.enable",
        None,
        json!({"bot_id": card["bot_id"]}),
    );
    assert_eq!(code(&enable), "UNSUPPORTED_FEATURE");
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": card["bot_id"]}),
    ));
    let listed = ok(&f.owner.call(&mut net, "bot.list", None, json!({})));
    assert!(listed["bots"].as_array().unwrap().is_empty());
}
