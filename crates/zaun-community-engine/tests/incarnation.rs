//! The host database's incarnation (§6.3, F9) in the welcome, and cursors from another
//! incarnation: a cursor ahead of a stream's head answers `resync`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_engine::HostSecret;
use zaun_community_engine::db::DbError;
use zaun_community_engine::{Engine, EngineError, HostKeys};

#[test]
fn the_welcome_names_the_incarnation_kept_across_restarts_until_regenerated() {
    let mut net = Net::new();
    let mut f = community(&mut net, "inc", 1);
    let c = f.genesis.community_id;
    let first = f.members[0].hello(&mut net, Some(c))["incarnation"].clone();
    assert_eq!(first, json!(net.engine.incarnation()));
    net.restart();
    assert_eq!(f.members[0].hello(&mut net, Some(c))["incarnation"], first);
    let fresh = net.engine.regenerate_incarnation().unwrap();
    let second = f.members[0].hello(&mut net, Some(c))["incarnation"].clone();
    assert_eq!(second, json!(fresh));
    assert_ne!(second, first);
    net.restart();
    assert_eq!(f.members[0].hello(&mut net, Some(c))["incarnation"], second);
}

#[test]
fn a_member_cursor_ahead_of_the_stream_head_answers_resync_required() {
    let mut net = Net::new();
    let mut f = community(&mut net, "ahead", 1);
    let m = &mut f.members[0];
    let head = ok(&m.call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "member", "after": 0, "limit": 200 }),
    ))["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["sequence"].as_u64())
        .max()
        .unwrap_or(0);
    let at_head = m.call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "member", "after": head, "limit": 200 }),
    );
    assert_eq!(ok(&at_head)["events"], json!([]));
    let ahead = m.call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "member", "after": head + 1, "limit": 200 }),
    );
    assert_eq!(code(&ahead), "RESYNC_REQUIRED");
    assert_eq!(ahead["error"]["stream"], "member");
}

#[test]
fn a_channel_cursor_ahead_of_the_stream_head_answers_resync_required() {
    let mut net = Net::new();
    let mut f = community(&mut net, "ahead-ch", 1);
    let general = f.general;
    let ahead = f.members[0].call(
        &mut net,
        "sync.events",
        Some(general),
        json!({ "stream": "channel", "channel_id": general, "after": 1_000, "limit": 50 }),
    );
    assert_eq!(code(&ahead), "RESYNC_REQUIRED");
    assert_eq!(ahead["error"]["channel_id"], json!(general));
}

#[test]
fn sync_resume_answers_streams_whose_cursors_are_ahead_in_resync() {
    let mut net = Net::new();
    let mut f = community(&mut net, "resume", 1);
    let general = f.general;
    let body = ok(&f.members[0].call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 1_000, "channels": [{ "channel_id": general, "after": 1_000 }] }),
    ));
    let resync = body["resync"].as_array().unwrap();
    assert!(resync.contains(&json!({ "stream": "member" })), "{body}");
    assert!(
        resync.contains(&json!({ "stream": "channel", "channel_id": general })),
        "{body}"
    );
    assert!(body["member"].is_null(), "{body}");
}

#[test]
fn another_secret_key_does_not_open_the_database() {
    let net = Net::new();
    let path = net.path.clone();
    let keys = HostKeys {
        host: net.host_key(),
        secret: HostSecret::generate().unwrap(),
    };
    drop(net.engine);
    let opened = Engine::open(&path, keys, net.config.clone(), net.clock.clone());
    assert!(matches!(
        opened,
        Err(EngineError::Db(DbError::SecretKeyMismatch))
    ));
}
