//! Bots in tests: a host with bots on, `.zbot` packages built in the test, uploads the engine
//! reads through an in-memory [`PackageFiles`], and a hosted bot's local connection.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use zaun_community_engine::bot_policy::{BotPolicy, PackageFiles, bot_ref};
use zaun_community_engine::transport::{FileRef, Inbound, TransportRef};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::ids::{AttachmentId, BotId, ChannelId};
use zaun_community_protocol::signed::{
    BotPackage, SignedObject, write_package, write_unsigned_package,
};

use crate::support::{Client, Net, ok};

/// Uploaded files by attachment, shared with the engine.
#[derive(Clone, Default)]
pub struct Files(pub Arc<Mutex<HashMap<FileRef, Vec<u8>>>>);

impl PackageFiles for Files {
    fn read(&self, file: FileRef) -> Option<Vec<u8>> {
        self.0.lock().ok()?.get(&file).cloned()
    }
}

/// A host with open creation, attachments, and bots under `policy`.
pub fn net(policy: BotPolicy) -> (Net, Files) {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        bots: Some(policy),
        ..EngineConfig::default()
    });
    let files = Files::default();
    net.engine.set_package_files(Box::new(files.clone()));
    (net, files)
}

/// A policy that accepts unsigned packages.
pub fn dev_policy() -> BotPolicy {
    BotPolicy {
        allow_unsigned: true,
        ..BotPolicy::default()
    }
}

/// A manifest JSON.
pub fn manifest(app: &str, version: &str, permissions: u64, caps: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"app_id": app, "version": version, "name": "Ping",
        "permissions": permissions.to_string(), "capabilities": caps}))
    .unwrap()
}

thread_local! {
    /// The world packages are built for (0.1.0 unless a test changes it).
    pub static WORLD: std::cell::RefCell<String> =
        std::cell::RefCell::new("zaun:bot/bot@0.1.0".to_owned());
}

fn header(
    app: &str,
    version: &str,
    key: &SecretKey,
    manifest: &[u8],
    component: &[u8],
) -> BotPackage {
    BotPackage {
        app_id: app.into(),
        version: version.into(),
        publisher_key: Some(key.public_key()),
        world: WORLD.with(|w| w.borrow().clone()),
        manifest_sha3: content_hash(manifest),
        component_sha3: content_hash(component),
        created_at: 1,
    }
}

/// A `.zbot` file signed by `key`, or unsigned when `key` is `None`.
pub fn package(app: &str, version: &str, key: Option<&SecretKey>, manifest: &[u8]) -> Vec<u8> {
    let component = format!("component of {app} {version}").into_bytes();
    match key {
        Some(k) => write_package(
            &header(app, version, k, manifest, &component)
                .sign(k)
                .unwrap(),
            manifest,
            &component,
        )
        .unwrap(),
        None => {
            let any = SecretKey::generate().unwrap();
            write_unsigned_package(
                &header(app, version, &any, manifest, &component),
                manifest,
                &component,
            )
            .unwrap()
        }
    }
}

/// Uploads `bytes` as `who` to `ch`; returns the stored attachment.
pub fn upload(
    net: &mut Net,
    files: &Files,
    who: &mut Client,
    ch: ChannelId,
    bytes: &[u8],
) -> AttachmentId {
    let body = ok(&who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "bot.zbot",
        "size": bytes.len(), "mime": "application/octet-stream",
        "sha3_256": zaun_community_protocol::b64::encode(&content_hash(bytes)), "keep": true}),
    ));
    let id: AttachmentId = serde_json::from_value(body["attachment_id"].clone()).unwrap();
    net.feed(Inbound::FileOffered {
        from: who.tref.clone(),
        offer: "o".into(),
        caption: caption(id),
        size: bytes.len() as u64,
    });
    let file = FileRef {
        community: who.community.unwrap(),
        attachment: id,
    };
    files.0.lock().unwrap().insert(file, bytes.to_vec());
    net.feed(Inbound::FileReceived {
        file,
        size: bytes.len() as u64,
        sha3_256: content_hash(bytes),
    });
    net.transport.controls.clear();
    who.pull(net);
    id
}

/// Uploads and installs `bytes` as `who` with `extra` body fields; returns the response.
pub fn install(
    net: &mut Net,
    files: &Files,
    who: &mut Client,
    ch: ChannelId,
    bytes: &[u8],
    extra: Value,
) -> Value {
    let id = upload(net, files, who, ch, bytes);
    let mut body = json!({"package": id});
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        b.extend(e.clone());
    }
    who.call(net, "bot.install", None, body)
}

/// The bot id of a card.
pub fn bot_id(card: &Value) -> BotId {
    serde_json::from_value(card["bot_id"].clone()).unwrap()
}

/// Opens bot `bot`'s local connection and says hello; the client is bound to its member.
pub fn connect_bot(
    net: &mut Net,
    card: &Value,
    community: zaun_community_protocol::ids::CommunityId,
) -> Client {
    let mut bot = Client::new("bot");
    bot.tref = TransportRef(bot_ref(bot_id(card)));
    net.feed(Inbound::Opened(bot.tref.clone()));
    bot.hello(net, Some(community));
    bot.community = Some(community);
    bot.member = Some(serde_json::from_value(card["member_id"].clone()).unwrap());
    bot
}

/// The `bot:` transport reference of a card's bot.
pub fn bot_tref(card: &Value) -> TransportRef {
    TransportRef(bot_ref(bot_id(card)))
}
