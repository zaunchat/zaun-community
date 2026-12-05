//! Bot secrets at rest (migration 0015): a hosted bot's member secret and its settings' values
//! are sealed in `host.db` under the host key, sealed on open when an older host left them in
//! the clear, and travel opened inside an (encrypted) bundle to be sealed again by the
//! importing host under its own key.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod admin_common;
mod bot_kit;
mod support;

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;

use admin_common::Root;
use bot_kit::{Files, bot_id, dev_policy, install, package};
use rusqlite::Connection;
use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::bot_policy::BotLoad;
use zaun_community_engine::export::{
    Authority, FileSink, FileSource, Record, RecordSink, RecordSource,
};
use zaun_community_engine::transport::FileRef;
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig, VoiceConfig};
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};
use zaun_community_protocol::ids::BotId;

const TOKEN: &str = "s3cret-token-of-the-music-bot";
const VOICE_BITS: u64 = 1 | 1 << 16 | 1 << 32 | 1 << 33;

fn net() -> (Net, Files) {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        bots: Some(dev_policy()),
        voice: Some(VoiceConfig::default()),
        ..EngineConfig::default()
    });
    let files = Files::default();
    net.engine.set_package_files(Box::new(files.clone()));
    (net, files)
}

fn manifest() -> Vec<u8> {
    serde_json::to_vec(&json!({"app_id": "org.example.music", "version": "1.0.0",
        "name": "Music", "permissions": VOICE_BITS.to_string(),
        "capabilities": {"voice": true},
        "config": {"token": {"description": "API token", "secret": true},
                   "greeting": {"description": "Greeting"}}}))
    .unwrap()
}

/// A host with a community whose voice bot has a secret setting.
fn with_bot() -> (Net, support::Fixture, BotId) {
    let (mut net, files) = net();
    let mut f = community(&mut net, "sealed", 0);
    let p = package("org.example.music", "1.0.0", None, &manifest());
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &p,
        json!({}),
    ));
    let set = json!({"bot_id": card["bot_id"], "set": {"token": TOKEN, "greeting": "hi"}});
    ok(&f.owner.call(&mut net, "bot.configure", None, set));
    (net, f, bot_id(&card))
}

fn load(net: &Net, bot: BotId) -> BotLoad {
    net.engine
        .hosted_bots()
        .into_iter()
        .find(|l| l.bot_id == bot)
        .expect("the bot loads")
}

fn token(l: &BotLoad) -> Option<String> {
    l.config
        .0
        .iter()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.clone())
}

fn raw(net: &Net) -> Connection {
    Connection::open(&net.path).unwrap()
}

/// `host.db` and its WAL as they are on disk.
fn disk_bytes(db: &Path) -> Vec<u8> {
    let mut all = std::fs::read(db).unwrap();
    let wal = db.with_extension("db-wal");
    if let Ok(w) = std::fs::read(wal) {
        all.extend(w);
    }
    all
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// (member_secret, member_secret_sealed length, plaintext config values, sealed values).
fn columns(conn: &Connection) -> (Option<Vec<u8>>, Option<i64>, i64, i64) {
    let (plain, sealed) = conn
        .query_row(
            "SELECT member_secret, length(member_secret_sealed) FROM bots",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let (values, seals) = conn
        .query_row(
            "SELECT count(value), count(sealed) FROM bot_config",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    (plain, sealed, values, seals)
}

#[test]
fn a_bots_member_secret_and_settings_are_sealed_in_host_db() {
    let (net, _f, bot) = with_bot();
    let l = load(&net, bot);
    assert_eq!(
        token(&l).as_deref(),
        Some(TOKEN),
        "the bot still gets its value"
    );
    let secret = *l.voice_key.expect("a voice key").0.expose_secret();
    assert_eq!(columns(&raw(&net)), (None, Some(105), 0, 2));
    let disk = disk_bytes(&net.path);
    assert!(
        !contains(&disk, TOKEN.as_bytes()),
        "the token is not on disk"
    );
    assert!(
        !contains(&disk, &secret),
        "the member secret is not on disk"
    );
}

#[test]
fn plaintext_left_by_an_older_host_is_sealed_when_the_engine_opens() {
    let (mut net, _f, bot) = with_bot();
    let secret = *load(&net, bot).voice_key.unwrap().0.expose_secret();
    // What migration 0015 leaves behind on a 0.4.x database: the values in the clear.
    let conn = raw(&net);
    conn.execute(
        "UPDATE bots SET member_secret = ?1, member_secret_sealed = NULL",
        [secret.as_slice()],
    )
    .unwrap();
    conn.execute(
        "UPDATE bot_config SET value = ?1, sealed = NULL WHERE key = 'token'",
        [TOKEN],
    )
    .unwrap();
    conn.execute(
        "UPDATE bot_config SET value = 'hi', sealed = NULL WHERE key = 'greeting'",
        [],
    )
    .unwrap();
    drop(conn);
    assert!(contains(&disk_bytes(&net.path), TOKEN.as_bytes()));

    net.restart();
    assert_eq!(columns(&raw(&net)), (None, Some(105), 0, 2));
    let disk = disk_bytes(&net.path);
    assert!(
        !contains(&disk, TOKEN.as_bytes()),
        "sealed and the WAL truncated"
    );
    assert!(!contains(&disk, &secret));
    let l = load(&net, bot);
    assert_eq!(token(&l).as_deref(), Some(TOKEN));
    assert_eq!(l.voice_key.unwrap().0.expose_secret(), &secret);
}

#[derive(Default, Clone)]
struct Bundle(Vec<Record>, usize);

impl RecordSink for Bundle {
    fn chunk(&mut self, record: &[u8]) -> io::Result<()> {
        self.0.push(Record::Chunk(record.to_vec()));
        Ok(())
    }
    fn manifest(&mut self, record: &[u8]) -> io::Result<()> {
        self.0.push(Record::Manifest(record.to_vec()));
        Ok(())
    }
}

impl RecordSource for Bundle {
    fn rewind(&mut self) -> io::Result<()> {
        self.1 = 0;
        Ok(())
    }
    fn next_record(&mut self) -> io::Result<Option<Record>> {
        let r = self.0.get(self.1).cloned();
        self.1 += 1;
        Ok(r)
    }
}

#[derive(Default)]
struct NoFiles(HashMap<FileRef, Vec<u8>>);

impl FileSource for NoFiles {
    fn size(&mut self, file: FileRef) -> io::Result<Option<u64>> {
        Ok(self.0.get(&file).map(|b| b.len() as u64))
    }
    fn open(&mut self, _: FileRef) -> io::Result<Box<dyn Read + '_>> {
        Err(io::ErrorKind::NotFound.into())
    }
}

impl FileSink for NoFiles {
    fn create(&mut self, _: FileRef) -> io::Result<()> {
        Ok(())
    }
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn commit(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn discard(&mut self) {}
}

#[test]
fn a_bundle_carries_the_secrets_to_a_host_with_another_key() {
    let (mut old, mut f, bot) = with_bot();
    let secret = *load(&old, bot).voice_key.unwrap().0.expose_secret();
    let c = f.genesis.community_id;
    let (mut new, _) = net();
    // The owner delegates the community to the new host and says so on the old one.
    let root = Root::of(&f.genesis);
    let info = owner::HostInfo::new(new.host_public_key(), vec!["simplex:/new".to_owned()]);
    let g = delegate(&root.key, c, &info, 2, None, old.clock_now()).unwrap();
    let (signed, _) = publish_body(
        next_revision(&root.current, old.clock_now()),
        &root.key,
        Some(&g),
        None,
    )
    .unwrap();
    let authority = Authority {
        descriptor: signed.to_json(),
        delegation: g.to_json(),
    };
    let body = json!({"descriptor": authority.descriptor, "delegation": authority.delegation});
    ok(&f
        .owner
        .call(&mut old, "community.descriptor.publish", None, body));
    let mut bundle = Bundle::default();
    old.engine
        .export_community(c, &mut NoFiles::default(), &mut bundle)
        .unwrap();
    // Inside the (encrypted) bundle the values are opened, so the next host can use them.
    let all: Vec<u8> = bundle
        .0
        .iter()
        .flat_map(|r| match r {
            Record::Chunk(b) | Record::Manifest(b) => b.clone(),
        })
        .collect();
    assert!(contains(&all, TOKEN.as_bytes()));

    new.engine
        .import_community(&mut bundle, &mut NoFiles::default(), None)
        .unwrap();
    assert_eq!(columns(&raw(&new)), (None, Some(105), 0, 2));
    assert!(!contains(&disk_bytes(&new.path), TOKEN.as_bytes()));
    let l = load(&new, bot);
    assert_eq!(
        token(&l).as_deref(),
        Some(TOKEN),
        "opens under the new host's key"
    );
    assert_eq!(l.voice_key.unwrap().0.expose_secret(), &secret);
}
