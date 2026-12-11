//! Uploads in progress per member (specification §12 "Rate limits"): a member's kept uploads
//! still awaiting or receiving their file are capped by its standing, refused past it with
//! `RATE_LIMITED{reason: "concurrent"}`, and each slot frees as the upload is stored, fails,
//! or is dropped with the member's last connection.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{limited, reason, wait_of};
use crate::membership_kit::count;
use crate::support::{Client, Net, community, ok};
use serde_json::{Value, json};
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::command::object::UploadFailure;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId};

fn net() -> Net {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    });
    // One slot at standing 100 %: the owner (400 %) gets four.
    let cfg = net.engine.abuse_config();
    net.engine
        .set_abuse_config(zaun_community_engine::AbuseConfig { uploads: 1, ..cfg });
    net
}

fn declare(net: &mut Net, who: &mut Client, ch: ChannelId, i: u8) -> Value {
    who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": format!("f{i}.bin"), "size": 3, "mime": "application/octet-stream",
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(&[i, i, i])),
            "keep": true}),
    )
}

fn id_of(r: &Value) -> AttachmentId {
    serde_json::from_value(ok(r)["attachment_id"].clone()).unwrap()
}

fn file(who: &Client, id: AttachmentId) -> FileRef {
    FileRef {
        community: who.community.unwrap(),
        attachment: id,
    }
}

fn waiting(net: &Net) -> i64 {
    count(
        net,
        "SELECT count(*) FROM attachments WHERE state = 'receiving'",
    )
}

#[test]
fn uploads_past_the_cap_wait_and_each_ending_frees_a_slot() {
    let mut net = net();
    let mut f = community(&mut net, "Up", 0);
    let ch = f.general;
    let owner = &mut f.owner;
    let ids: Vec<_> = (0..4u8)
        .map(|i| id_of(&declare(&mut net, owner, ch, i)))
        .collect();
    let r = declare(&mut net, owner, ch, 4);
    assert!(limited(&r), "{r}");
    assert_eq!(reason(&r).as_deref(), Some("concurrent"));
    assert_eq!(r["error"]["scope"], "member");
    assert_eq!(r["error"]["category"], "attachments");
    assert!((1_000..=5_000).contains(&wait_of(&r)), "{r}");
    // One is stored: a slot frees.
    net.feed(Inbound::FileOffered {
        from: owner.tref.clone(),
        offer: "o".into(),
        caption: caption(ids[0]),
        size: 3,
    });
    net.feed(Inbound::FileReceived {
        file: file(owner, ids[0]),
        size: 3,
        sha3_256: content_hash(&[0, 0, 0]),
    });
    ok(&declare(&mut net, owner, ch, 4));
    assert!(limited(&declare(&mut net, owner, ch, 5)));
    // One fails: another frees.
    net.feed(Inbound::FileOffered {
        from: owner.tref.clone(),
        offer: "o".into(),
        caption: caption(ids[1]),
        size: 3,
    });
    net.feed(Inbound::FileFailed {
        file: file(owner, ids[1]),
        reason: UploadFailure::Transfer,
    });
    ok(&declare(&mut net, owner, ch, 5));
    assert_eq!(waiting(&net), 4);
}

#[test]
fn closing_the_last_connection_drops_the_uploads_no_file_was_offered_for() {
    let mut net = net();
    let mut f = community(&mut net, "Gone", 0);
    let ch = f.general;
    for i in 0..4u8 {
        ok(&declare(&mut net, &mut f.owner, ch, i));
    }
    assert_eq!(waiting(&net), 4);
    net.feed(Inbound::Closed(f.owner.tref.clone()));
    net.advance(1_000);
    assert_eq!(waiting(&net), 0);
}

#[test]
fn an_ordinary_uploader_is_never_refused_one_at_a_time() {
    let mut net = net();
    let mut f = community(&mut net, "Calm", 0);
    let ch = f.general;
    let owner = &mut f.owner;
    // Twenty files, each stored before the next is declared.
    for i in 0..20u8 {
        let id = id_of(&declare(&mut net, owner, ch, i));
        net.feed(Inbound::FileOffered {
            from: owner.tref.clone(),
            offer: "o".into(),
            caption: caption(id),
            size: 3,
        });
        net.feed(Inbound::FileReceived {
            file: file(owner, id),
            size: 3,
            sha3_256: content_hash(&[i, i, i]),
        });
        net.advance(7_000);
    }
}
