//! Custom emoji and sticker test helpers: a host with an inspectable image store, minimal
//! images, and uploading and creating as a member (specification §8.16).
#![allow(dead_code)]

use serde_json::{Value, json};
use zaun_community_engine::expression_store::{ExpressionLimits, MemoryStore};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::expression::UPLOAD_CHUNK_MAX;
use zaun_community_protocol::ids::ExpressionId;

use crate::support::{Client, Net, ok};

/// A host with open creation, `limits`, and a memory store the test can look into.
pub fn host_with(limits: Option<ExpressionLimits>) -> (Net, MemoryStore) {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        expressions: limits,
        ..EngineConfig::default()
    });
    let store = MemoryStore::default();
    net.engine.set_expression_store(Box::new(store.clone()));
    (net, store)
}

/// [`host_with`] the default limits.
pub fn host() -> (Net, MemoryStore) {
    host_with(Some(ExpressionLimits::default()))
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0; 4]);
    out
}

/// A `w`×`h` PNG whose image data is `fill` (to make distinct images and sizes), with
/// `extra` chunks before it.
pub fn png_with(w: u32, h: u32, fill: &[u8], extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    for (kind, data) in extra {
        out.extend(chunk(kind, data));
    }
    out.extend(chunk(b"IDAT", fill));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// A small distinct PNG.
pub fn png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    png_with(w, h, &[seed; 16], &[])
}

/// base64url of the image's SHA3-256.
pub fn hash(bytes: &[u8]) -> String {
    b64::encode(&content_hash(bytes))
}

/// Uploads `bytes` in pieces; returns the last response.
pub fn upload(net: &mut Net, who: &mut Client, bytes: &[u8]) -> Value {
    let mut last = Value::Null;
    for (i, piece) in bytes.chunks(UPLOAD_CHUNK_MAX).enumerate() {
        last = who.call(
            net,
            "expression.upload",
            None,
            json!({"sha3_256": hash(bytes), "size": bytes.len(),
                "offset": i * UPLOAD_CHUNK_MAX, "data": b64::encode(piece)}),
        );
    }
    last
}

/// `expression.create` of an already uploaded image.
pub fn create(net: &mut Net, who: &mut Client, body: Value) -> Value {
    who.call(net, "expression.create", None, body)
}

/// Uploads `bytes` and creates an emoji named `name`; returns the response.
pub fn emoji(net: &mut Net, who: &mut Client, name: &str, bytes: &[u8]) -> Value {
    upload(net, who, bytes);
    create(
        net,
        who,
        json!({"kind": {"t": "emoji"}, "name": name, "sha3_256": hash(bytes), "mime": "image/png"}),
    )
}

/// Uploads `bytes` and creates a sticker named `name`; returns the response.
pub fn sticker(net: &mut Net, who: &mut Client, name: &str, bytes: &[u8]) -> Value {
    upload(net, who, bytes);
    create(
        net,
        who,
        json!({"kind": {"t": "sticker"}, "name": name, "sha3_256": hash(bytes),
            "mime": "image/png", "tag": "😺", "description": "a cat"}),
    )
}

/// The id of a created expression.
pub fn id_of(resp: &Value) -> ExpressionId {
    serde_json::from_value(ok(resp)["expression_id"].clone()).unwrap()
}

/// Uploads `bytes` as the member's avatar image, in pieces; returns the last response.
pub fn avatar_upload(net: &mut Net, who: &mut Client, bytes: &[u8]) -> Value {
    let mut last = Value::Null;
    for (i, piece) in bytes.chunks(UPLOAD_CHUNK_MAX).enumerate() {
        last = who.call(
            net,
            "member.avatar.upload",
            None,
            json!({"sha3_256": hash(bytes), "size": bytes.len(),
                "offset": i * UPLOAD_CHUNK_MAX, "data": b64::encode(piece)}),
        );
    }
    last
}

/// A GIF89a of `frames` frames of `side`², each carrying `fill` bytes of image data.
pub fn gif(side: u16, frames: usize, fill: usize) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&[0x80, 0, 0]);
    out.extend_from_slice(&[0; 6]);
    for f in 0..frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 0, 10, 0, 0, 0]);
        out.push(0x2c);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&side.to_le_bytes());
        out.extend_from_slice(&side.to_le_bytes());
        out.extend_from_slice(&[0, 2]);
        let mut left = fill.max(1);
        while left > 0 {
            let n = left.min(255);
            out.push(u8::try_from(n).unwrap());
            out.extend(std::iter::repeat_n(u8::try_from(f % 251).unwrap(), n));
            left -= n;
        }
        out.push(0);
    }
    out.push(0x3b);
    out
}
