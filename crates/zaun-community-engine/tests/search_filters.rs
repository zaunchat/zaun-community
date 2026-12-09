//! `message.search` filters (specification §8.5): `from:`, `mentions:`, `has:`, `in:`, the
//! time bounds and the author type, each alone and with words.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::search_kit;
use crate::support;

use search_kit::{channel, post, search, texts};
use serde_json::{Value, json};
use support::{Client, Net, community, mark_external_bot, ok};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId};

fn sorted(page: &Value) -> Vec<String> {
    let mut t = texts(page);
    t.sort();
    t
}

/// Uploads a small file declared `mime`, kept on the host, and returns the stored attachment.
fn stored(net: &mut Net, who: &mut Client, ch: ChannelId, mime: &str) -> AttachmentId {
    let bytes = mime.as_bytes();
    let body = json!({"name": "file.bin", "size": bytes.len(), "mime": mime,
        "sha3_256": zaun_community_protocol::b64::encode(&content_hash(bytes)), "keep": true});
    let up = ok(&who.call(net, "attachment.upload", Some(ch), body));
    let id: AttachmentId = serde_json::from_value(up["attachment_id"].clone()).unwrap();
    let size = bytes.len() as u64;
    let from = who.tref.clone();
    net.feed(Inbound::FileOffered {
        from,
        offer: "o".into(),
        caption: caption(id),
        size,
    });
    let file = FileRef {
        community: who.community.unwrap(),
        attachment: id,
    };
    net.feed(Inbound::FileReceived {
        file,
        size,
        sha3_256: content_hash(bytes),
    });
    net.transport.controls.clear();
    who.pull(net);
    id
}

#[test]
fn from_mentions_and_channels_narrow_the_hits() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Filters", 2);
    let (g, other) = (f.general, channel(&mut net, &mut f.owner, "other"));
    let (m0, m1) = (f.members[0].member.unwrap(), f.members[1].member.unwrap());
    post(&mut net, &mut f.owner, g, "llama by the owner");
    post(&mut net, &mut f.members[0], g, "llama by a member");
    post(&mut net, &mut f.members[0], other, "llama elsewhere");
    let mention = json!({ "everyone": false, "members": [m1], "roles": [] });
    let body = json!({ "content": "hello llama friend", "mentions": mention });
    ok(&f.owner.call(&mut net, "message.send", Some(g), body));
    let q = |extra: Value| {
        let mut body = json!({ "content": "llama" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let o = &mut f.owner;
    let from = search(&mut net, o, q(json!({ "author_ids": [m0] })));
    assert_eq!(sorted(&from), ["llama by a member", "llama elsewhere"]);
    let inside = search(
        &mut net,
        o,
        q(json!({ "author_ids": [m0], "channel_ids": [g] })),
    );
    assert_eq!(sorted(&inside), ["llama by a member"]);
    let named = search(&mut net, o, json!({ "mentions": [m1] }));
    assert_eq!(sorted(&named), ["hello llama friend"]);
    assert_eq!(search(&mut net, o, json!({ "mentions": [m0] }))["total"], 0);
    let without_words = search(&mut net, o, json!({ "channel_ids": [other] }));
    assert_eq!(sorted(&without_words), ["llama elsewhere"]);
}

#[test]
fn before_and_after_are_exclusive_times() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Times", 0);
    let g = f.general;
    let mut at = Vec::new();
    for i in 0..3 {
        post(&mut net, &mut f.owner, g, &format!("tick {i}"));
        at.push(net.clock.now_ms());
    }
    let body = json!({ "content": "tick", "after": at[0], "before": at[2] });
    assert_eq!(texts(&search(&mut net, &mut f.owner, body)), ["tick 1"]);
    // A day as the client converts `during:`: [start, end) → after start − 1, before end.
    let body = json!({ "after": at[1] - 1, "before": at[1] + 1 });
    assert_eq!(texts(&search(&mut net, &mut f.owner, body)), ["tick 1"]);
}

#[test]
fn has_tells_links_embeds_and_files_apart() {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    });
    let mut f = community(&mut net, "Has", 1);
    let g = f.general;
    post(&mut net, &mut f.owner, g, "plain words");
    post(&mut net, &mut f.owner, g, "see HTTPS://example.org/x");
    // Embeds are for bots only.
    mark_external_bot(&net, f.genesis.community_id, f.members[0].member.unwrap());
    let embed =
        json!({ "content": "card", "embeds": [{ "title": "T", "url": "https://e.example" }] });
    ok(&f.members[0].call(&mut net, "message.send", Some(g), embed));
    for (mime, text) in [
        ("image/png", "a picture"),
        ("video/mp4", "a clip"),
        ("audio/ogg", "a song"),
        ("application/pdf", "a paper"),
    ] {
        let id = stored(&mut net, &mut f.owner, g, mime);
        let body = json!({ "content": text, "attachments": [id] });
        ok(&f.owner.call(&mut net, "message.send", Some(g), body));
    }
    let has = |net: &mut Net, f: &mut support::Fixture, kinds: Value| {
        sorted(&search(net, &mut f.owner, json!({ "has": kinds })))
    };
    assert_eq!(
        has(&mut net, &mut f, json!(["link"])),
        ["card", "see HTTPS://example.org/x"]
    );
    assert_eq!(has(&mut net, &mut f, json!(["embed"])), ["card"]);
    assert_eq!(has(&mut net, &mut f, json!(["image"])), ["a picture"]);
    assert_eq!(has(&mut net, &mut f, json!(["video"])), ["a clip"]);
    assert_eq!(has(&mut net, &mut f, json!(["sound"])), ["a song"]);
    let files = ["a clip", "a paper", "a picture", "a song"];
    assert_eq!(has(&mut net, &mut f, json!(["file"])), files);
    assert!(
        has(&mut net, &mut f, json!(["file", "embed"])).is_empty(),
        "every kind must hold"
    );
    assert!(has(&mut net, &mut f, json!(["sticker"])).is_empty());
    // A sticker row as `message.send` stores one (the image store is not under test).
    let with_sticker = post(&mut net, &mut f.owner, g, "a sticker");
    let db = rusqlite::Connection::open(&net.path).unwrap();
    db.execute(
        "INSERT INTO message_stickers (community_id, message_id, position, expression_id) \
         VALUES (?1, ?2, 0, ?3)",
        rusqlite::params![
            f.genesis.community_id.as_bytes(),
            with_sticker.as_bytes(),
            [7u8; 16]
        ],
    )
    .unwrap();
    assert_eq!(has(&mut net, &mut f, json!(["sticker"])), ["a sticker"]);
}
