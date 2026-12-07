//! Relay-only uploads in engine tests: a toy sender description, `relay:<server>:<encrypted
//! size>`, that a fake host check reads as zaun-host's reads a real one.
#![allow(dead_code, clippy::unwrap_used)]

use serde_json::{Value, json};
use zaun_community_engine::transport::{Control, RelayFile};
use zaun_community_engine::{
    AttachmentLimits, CreationPolicy, EngineConfig, RelayQuery, RelayRefusal,
};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MessageId};

use crate::support::{Client, Net, ok};

/// The file server the hosts of these tests download from.
pub const SERVER: &str = "xftp://a.example.org";

/// A toy sender description of a file of `encrypted` bytes on `server`.
pub fn description(server: &str, encrypted: u64) -> String {
    format!("relay:{server}:{encrypted}")
}

/// The fake check: a toy description whose server the host lists and whose encrypted size
/// fits the limit (and the declared size) with 1 KiB of overhead.
pub fn check(q: &RelayQuery<'_>) -> Result<(), RelayRefusal> {
    let rest = q
        .description
        .strip_prefix("relay:")
        .ok_or(RelayRefusal::Malformed)?;
    let (server, size) = rest.rsplit_once(':').ok_or(RelayRefusal::Malformed)?;
    let size: u64 = size.parse().map_err(|_| RelayRefusal::Malformed)?;
    if !q.file_servers.iter().any(|s| s == server) {
        return Err(RelayRefusal::Server);
    }
    if size > q.max_bytes + 1024 || size > q.size + 1024 {
        return Err(RelayRefusal::TooLarge);
    }
    Ok(())
}

/// A host taking relay-only uploads on [`SERVER`], with `limits`.
pub fn config(limits: AttachmentLimits) -> EngineConfig {
    EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(limits),
        file_servers: vec![SERVER.to_owned()],
        relay_check: Some(check),
        ..EngineConfig::default()
    }
}

/// `attachment.upload` of `bytes` as relay-only, described by `described`.
pub fn upload(
    net: &mut Net,
    who: &mut Client,
    ch: ChannelId,
    bytes: &[u8],
    described: &str,
) -> Value {
    who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "cat.png", "size": bytes.len(), "mime": "image/png",
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(bytes)),
            "file": {"description": described}}),
    )
}

/// A relay-only upload of `bytes` on [`SERVER`] that the host took: its id.
pub fn uploaded(net: &mut Net, who: &mut Client, ch: ChannelId, bytes: &[u8]) -> AttachmentId {
    let body = ok(&upload(
        net,
        who,
        ch,
        bytes,
        &description(SERVER, bytes.len() as u64 + 512),
    ));
    serde_json::from_value(body["attachment_id"].clone()).unwrap()
}

/// Posts `ids` in `ch`; the message id.
pub fn post(net: &mut Net, who: &mut Client, ch: ChannelId, ids: &[AttachmentId]) -> MessageId {
    let body = ok(&who.call(
        net,
        "message.send",
        Some(ch),
        json!({"content": "files", "attachments": ids}),
    ));
    serde_json::from_value(body["message_id"].clone()).unwrap()
}

/// The relay files the host was asked to take off the servers, by attachment.
pub fn deleted(controls: &[Control]) -> Vec<(AttachmentId, RelayFile)> {
    controls
        .iter()
        .filter_map(|c| match c {
            Control::DeleteRelay { file, relay } => Some((file.attachment, relay.clone())),
            _ => None,
        })
        .collect()
}

/// A column of attachment `a` in the database, as SQLite gives it.
pub fn column(net: &Net, a: AttachmentId, col: &str) -> rusqlite::types::Value {
    let db = rusqlite::Connection::open(&net.path).unwrap();
    db.query_row(
        &format!("SELECT {col} FROM attachments WHERE attachment_id = ?1"),
        [a.as_bytes()],
        |r| r.get(0),
    )
    .unwrap()
}
