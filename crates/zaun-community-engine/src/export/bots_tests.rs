#![allow(clippy::unwrap_used, clippy::expect_used)]

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::{BotState, SourceKind};
use zaun_community_protocol::crypto::{SecretKey, content_hash, publisher_id};
use zaun_community_protocol::ids::{BotId, CommunityId, PublisherId};
use zaun_community_protocol::signed::{BotPackage, SignedObject, write_package};

use super::settle;
use crate::bot_policy::{BotPolicy, InstallPolicy};
use crate::db::MIGRATIONS;
use crate::repo::bots;

const C: [u8; 32] = [1; 32];

fn package(app: &str, version: &str, key: &SecretKey) -> Vec<u8> {
    let manifest = format!(
        r#"{{"app_id":"{app}","version":"{version}","name":"Ping","permissions":"0","capabilities":{{}}}}"#
    )
    .into_bytes();
    let component = b"component".to_vec();
    let header = BotPackage {
        app_id: app.into(),
        version: version.into(),
        publisher_key: Some(key.public_key()),
        world: "zaun:bot/bot@0.1.0".into(),
        manifest_sha3: content_hash(&manifest),
        component_sha3: content_hash(&component),
        created_at: 1,
    };
    write_package(&header.sign(key).unwrap(), &manifest, &component).unwrap()
}

/// A database with every migration and foreign keys off (only `bots` and `bot_packages`
/// matter here).
fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    for m in MIGRATIONS {
        conn.execute_batch(m.sql).unwrap();
    }
    conn
}

/// Inserts a hosted bot `n` running `running`, with `pending` waiting, signed by `key`, as a
/// forged bundle would: claiming the official registry.
fn bot(conn: &Connection, n: u8, key: &SecretKey, running: &[u8], pending: Option<&[u8]>) -> BotId {
    let c = CommunityId::from_slice(&C).unwrap();
    for bytes in std::iter::once(running).chain(pending) {
        bots::put_package(conn, c, content_hash(bytes), bytes, 1).unwrap();
    }
    let id = [n; 16];
    conn.execute(
        "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, signed, \
         publisher, package_sha3, pending_sha3, grants, state, installed_at, updated_at, \
         granted_at, source_kind, source_registry_id, source_registry_name, \
         pending_source_kind) VALUES (?1, ?2, ?3, 'hosted', ?9, 'Ping', \
         '1.0.0', 1, ?4, ?5, ?6, '{\"permissions\":\"0\",\"capabilities\":{}}', ?7, 1, 1, 1, \
         'official', ?8, 'official', 'official')",
        params![
            C.as_slice(),
            id.as_slice(),
            [n + 100; 16].as_slice(),
            publisher_id(&key.public_key()).as_bytes().as_slice(),
            content_hash(running).as_slice(),
            pending.map(|p| content_hash(p).to_vec()),
            if pending.is_some() {
                "pending_approval"
            } else {
                "enabled"
            },
            [9u8; 32].as_slice(),
            app_of(running),
        ],
    )
    .unwrap();
    BotId::from_slice(&id).unwrap()
}

/// The app id in a package's header (a tampered package keeps its header).
fn app_of(bytes: &[u8]) -> String {
    zaun_community_protocol::signed::parse_package(bytes)
        .map(|p| p.header.app_id)
        .unwrap_or_else(|_| "org.example.junk".into())
}

fn row(conn: &Connection, b: BotId) -> bots::BotRow {
    bots::get(conn, CommunityId::from_slice(&C).unwrap(), b)
        .unwrap()
        .unwrap()
}

#[test]
fn an_import_clears_every_source_and_checks_packages_again() {
    let conn = db();
    let key = SecretKey::generate().unwrap();
    let flip = |mut b: Vec<u8>| {
        let last = b.len() - 1;
        b[last] ^= 1;
        b
    };
    let a = |n: u8, v: &str| package(&format!("org.example.b{n}"), v, &key);
    let fine = bot(&conn, 1, &key, &a(1, "1.0.0"), Some(&a(1, "1.1.0")));
    let tampered = bot(&conn, 2, &key, &flip(a(2, "1.0.0")), None);
    let waiting_bad = bot(&conn, 3, &key, &a(3, "1.0.0"), Some(&flip(a(3, "1.1.0"))));
    let c = CommunityId::from_slice(&C).unwrap();

    let disabled = settle(&conn, c, Some(&BotPolicy::default())).unwrap();
    assert_eq!(disabled, 1);
    let r = row(&conn, fine);
    assert_eq!(
        (r.source, r.pending_source),
        (None, None),
        "no mark survives"
    );
    assert_eq!(r.state, BotState::PendingApproval);
    assert_eq!(row(&conn, tampered).state, BotState::Disabled);
    let r = row(&conn, waiting_bad);
    assert_eq!((r.state, r.pending_sha3), (BotState::Enabled, None));
}

#[test]
fn an_import_applies_this_hosts_install_policy() {
    let key = SecretKey::generate().unwrap();
    let pkg = package("org.example.ping", "1.0.0", &key);
    let c = CommunityId::from_slice(&C).unwrap();
    let registries = BotPolicy {
        install: InstallPolicy::Registries,
        ..BotPolicy::default()
    };
    let conn = db();
    let b = bot(&conn, 1, &key, &pkg, None);
    assert_eq!(settle(&conn, c, Some(&registries)).unwrap(), 1);
    assert_eq!(row(&conn, b).state, BotState::Disabled);

    let other = PublisherId::from_slice(&[7; 32]).unwrap();
    let trusted = |keys| BotPolicy {
        install: InstallPolicy::Publishers(keys),
        ..BotPolicy::default()
    };
    let conn = db();
    let b = bot(&conn, 1, &key, &pkg, None);
    assert_eq!(settle(&conn, c, Some(&trusted(vec![other]))).unwrap(), 1);
    assert_eq!(row(&conn, b).state, BotState::Disabled);
    let conn = db();
    let b = bot(&conn, 1, &key, &pkg, None);
    let mine = publisher_id(&key.public_key());
    assert_eq!(settle(&conn, c, Some(&trusted(vec![mine]))).unwrap(), 0);
    assert_eq!(row(&conn, b).state, BotState::Enabled);
    // A host without bots only clears the sources.
    let conn = db();
    let b = bot(&conn, 1, &key, &[1, 2, 3], None);
    assert_eq!(settle(&conn, c, None).unwrap(), 0);
    let r = row(&conn, b);
    assert_eq!(
        (r.state, r.source.map(|s| s.kind)),
        (BotState::Enabled, None::<SourceKind>)
    );
}
