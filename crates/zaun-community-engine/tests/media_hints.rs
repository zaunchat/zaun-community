//! Media hints (specification §8.5): the uploader's `width`, `height`, `duration_ms` and
//! ThumbHash `preview` are bounded by the host, stored, and carried in every attachment object
//! members receive, for relay-only and kept uploads alike.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::relay_common;
use crate::support;

use relay_common::{SERVER, config, description, post};
use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_engine::AttachmentLimits;
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::AttachmentId;

const BYTES: &[u8] = b"a picture with a known size";

fn hints() -> Value {
    json!({"width": 1920, "height": 1080, "duration_ms": 4_500,
        "preview": zaun_community_protocol::b64::encode(&[9; 25])})
}

fn body(extra: &Value, relay: bool) -> Value {
    let mut b = json!({"name": "a.mp4", "size": BYTES.len(), "mime": "video/mp4",
        "sha3_256": zaun_community_protocol::b64::encode(&content_hash(BYTES))});
    if relay {
        b["file"] = json!({"description": description(SERVER, 600)});
    } else {
        b["keep"] = json!(true);
    }
    for (k, v) in extra.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

fn same_hints(object: &Value) {
    for key in ["width", "height", "duration_ms", "preview"] {
        assert_eq!(object[key], hints()[key], "{key} in {object}");
    }
}

#[test]
fn hints_out_of_bounds_are_refused() {
    let mut net = Net::with_config(config(AttachmentLimits::default()));
    let mut f = community(&mut net, "Bounds", 0);
    let ch = f.general;
    let preview = zaun_community_protocol::b64::encode(&[1; 65]);
    for (bad, field) in [
        (json!({"width": 16_385, "height": 10}), "width"),
        (json!({"width": 10, "height": 0}), "height"),
        (json!({"width": 10}), "height"),
        (json!({"preview": preview}), "preview"),
    ] {
        for relay in [true, false] {
            let r = f
                .owner
                .call(&mut net, "attachment.upload", Some(ch), body(&bad, relay));
            assert_eq!(code(&r), "BAD_REQUEST", "{bad}");
            assert_eq!(r["error"]["field"], field, "{bad}");
        }
    }
}

#[test]
fn hints_round_trip_through_the_upload_its_update_and_history() {
    let mut net = Net::with_config(config(AttachmentLimits::default()));
    let mut f = community(&mut net, "Hints", 1);
    let ch = f.general;
    // Relay-only: the answer, then the message's history.
    let relay = ok(&f.owner.call(
        &mut net,
        "attachment.upload",
        Some(ch),
        body(&hints(), true),
    ));
    same_hints(&relay["attachment"]);
    let relay_id: AttachmentId = serde_json::from_value(relay["attachment_id"].clone()).unwrap();
    // Kept: `attachment.updated` once stored.
    let kept = ok(&f.owner.call(
        &mut net,
        "attachment.upload",
        Some(ch),
        body(&hints(), false),
    ));
    let kept_id: AttachmentId = serde_json::from_value(kept["attachment_id"].clone()).unwrap();
    net.feed(Inbound::FileOffered {
        from: f.owner.tref.clone(),
        offer: "o".into(),
        caption: caption(kept_id),
        size: BYTES.len() as u64,
    });
    net.feed(Inbound::FileReceived {
        file: FileRef {
            community: f.genesis.community_id,
            attachment: kept_id,
        },
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    f.owner.pull(&mut net);
    let updated = f.owner.events_of("attachment.updated");
    same_hints(&updated.last().unwrap()["body"]);
    post(&mut net, &mut f.owner, ch, &[relay_id, kept_id]);
    let page = ok(&f.members[0].call(&mut net, "message.history", Some(ch), json!({"limit": 5})));
    let files = page["messages"][0]["attachments"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(files.len(), 2);
    for file in &files {
        same_hints(file);
    }
    // And on download.
    let got = ok(&f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": relay_id}),
    ));
    same_hints(&got);
    // No hints: none on the wire.
    let plain = ok(&f.owner.call(
        &mut net,
        "attachment.upload",
        Some(ch),
        body(&json!({}), true),
    ));
    assert!(plain["attachment"].get("width").is_none());
}
