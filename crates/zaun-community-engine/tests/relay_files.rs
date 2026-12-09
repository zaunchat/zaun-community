//! Relay-only attachments (specification §8.5): the host takes the member's upload from its
//! sender description, never its bytes; serves it until it expires; and takes it off the
//! file servers on every delete path.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::relay_common;
use crate::support;

use relay_common::{SERVER, column, config, deleted, description, post, upload, uploaded};
use rusqlite::types::Value as Sql;
use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_engine::AttachmentLimits;
use zaun_community_engine::transport::Control;

const BYTES: &[u8] = b"a picture that never reaches the host";
const HOUR: u64 = 3_600_000;

fn net() -> Net {
    Net::with_config(config(AttachmentLimits::default()))
}

#[test]
fn a_relay_upload_never_brings_the_bytes_to_the_host_and_is_sent_from_the_members_upload() {
    let mut net = net();
    let mut f = community(&mut net, "Relay", 1);
    let ch = f.general;
    let described = description(SERVER, 600);
    let answer = ok(&upload(&mut net, &mut f.members[0], ch, BYTES, &described));
    assert_eq!(answer["attachment"]["availability"], "relay");
    let ends = answer["attachment"]["expires_at"].as_u64().unwrap();
    assert_eq!(
        ends,
        net.clock_now() + 46 * HOUR,
        "the host's relay lifetime"
    );
    let id = serde_json::from_value(answer["attachment_id"].clone()).unwrap();
    post(&mut net, &mut f.members[0], ch, &[id]);
    let got = ok(&f.owner.call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    ));
    assert_eq!(got["availability"], "relay");
    let controls = std::mem::take(&mut net.transport.controls);
    // No file is ever received or prepared: the host has no bytes to put anywhere.
    assert!(
        !controls.iter().any(|c| matches!(
            c,
            Control::ReceiveFile { .. } | Control::PrepareFile(_) | Control::FetchRelay { .. }
        )),
        "{controls:?}"
    );
    let sent = controls.iter().find_map(|c| match c {
        Control::SendFile { relay, file, .. } if file.attachment == id => relay.clone(),
        _ => None,
    });
    let relay = sent.expect("sent from the member's upload");
    assert_eq!(relay.sender.as_str(), described);
    assert_eq!((relay.size, relay.expires_at), (BYTES.len() as u64, ends));
    assert!(
        !format!("{controls:?}").contains(&described),
        "never printed"
    );
    // The description is sealed at rest.
    assert_eq!(column(&net, id, "relay_sender"), Sql::Null);
    let Sql::Blob(sealed) = column(&net, id, "relay_sender_sealed") else {
        panic!("sealed");
    };
    assert!(!sealed.windows(6).any(|w| w == b"relay:"));
}

#[test]
fn a_file_too_large_for_the_host_is_refused_from_its_description_alone() {
    let mut net = Net::with_config(config(AttachmentLimits {
        max_bytes: 1_000,
        ..AttachmentLimits::default()
    }));
    let mut f = community(&mut net, "Big", 0);
    let ch = f.general;
    // Declared small, but its chunks add up to far more than the limit allows.
    let r = upload(
        &mut net,
        &mut f.owner,
        ch,
        b"tiny",
        &description(SERVER, 4 << 20),
    );
    assert_eq!(code(&r), "PAYLOAD_TOO_LARGE");
    assert_eq!(r["error"]["limit"], 1_000);
    // A server the host does not list, or no description at all, is a bad request.
    let r = upload(
        &mut net,
        &mut f.owner,
        ch,
        b"tiny",
        &description("xftp://b", 600),
    );
    assert_eq!(
        (code(&r), r["error"]["field"].clone()),
        ("BAD_REQUEST".into(), json!("file"))
    );
    let r = upload(&mut net, &mut f.owner, ch, b"tiny", "party: recipient");
    assert_eq!(code(&r), "BAD_REQUEST");
    assert!(
        net.transport
            .controls
            .iter()
            .all(|c| !matches!(c, Control::ReceiveFile { .. }))
    );
}

#[test]
fn an_expired_relay_attachment_is_expired_and_its_keys_are_gone() {
    let mut net = net();
    let mut f = community(&mut net, "Expiry", 1);
    let ch = f.general;
    let id = uploaded(&mut net, &mut f.owner, ch, BYTES);
    post(&mut net, &mut f.owner, ch, &[id]);
    net.transport.controls.clear();
    net.advance(46 * HOUR);
    assert_eq!(column(&net, id, "state"), Sql::Text("expired".into()));
    assert_eq!(column(&net, id, "relay_sender_sealed"), Sql::Null);
    let forgotten = net
        .transport
        .controls
        .iter()
        .any(|c| matches!(c, Control::ForgetRelay(file) if file.attachment == id));
    assert!(forgotten, "the adapter forgets its upload too");
    let r = f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    );
    assert_eq!(code(&r), "NOT_FOUND");
    let page = ok(&f.members[0].call(&mut net, "message.history", Some(ch), json!({"limit": 5})));
    let files = &page["messages"][0]["attachments"];
    assert_eq!(files[0]["availability"], "expired", "{page}");
}

#[test]
fn a_description_the_servers_say_ends_sooner_ends_the_file_sooner() {
    let mut net = net();
    let mut f = community(&mut net, "Soon", 0);
    let ch = f.general;
    let soon = net.clock_now() + 10 * HOUR;
    let r = ok(&f.owner.call(
        &mut net,
        "attachment.upload",
        Some(ch),
        json!({"name": "a", "size": 3, "mime": "a/b",
            "sha3_256": zaun_community_protocol::b64::encode(&[0; 32]),
            "file": {"description": description(SERVER, 600), "expires_at": soon}}),
    ));
    assert_eq!(r["attachment"]["expires_at"], soon - 2 * HOUR);
}

#[test]
fn deleting_a_message_a_channel_or_a_banned_members_messages_takes_relay_uploads_off_the_servers() {
    let mut net = net();
    let mut f = community(&mut net, "Delete", 1);
    let ch = f.general;
    // The message deleted.
    let a = uploaded(&mut net, &mut f.owner, ch, BYTES);
    let m = post(&mut net, &mut f.owner, ch, &[a]);
    net.transport.controls.clear();
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": m}),
    ));
    let gone = deleted(&net.transport.controls);
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].0, a);
    assert_eq!(
        gone[0].1.sender.as_str(),
        description(SERVER, BYTES.len() as u64 + 512)
    );
    // A banned member's messages deleted with the ban.
    let b = uploaded(&mut net, &mut f.members[0], ch, BYTES);
    post(&mut net, &mut f.members[0], ch, &[b]);
    net.transport.controls.clear();
    let banned = f.members[0].member.unwrap();
    ok(&f.owner.call(
        &mut net,
        "member.ban",
        None,
        json!({"member_id": banned, "delete_messages_s": 3_600}),
    ));
    assert_eq!(
        deleted(&net.transport.controls)
            .iter()
            .map(|d| d.0)
            .collect::<Vec<_>>(),
        [b]
    );
    // The channel deleted: posted and unposted ones alike.
    let created = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"name": "pics", "kind": {"t": "text"}}),
    ));
    let pics = serde_json::from_value(created["channel_id"].clone()).unwrap();
    let c1 = uploaded(&mut net, &mut f.owner, pics, BYTES);
    post(&mut net, &mut f.owner, pics, &[c1]);
    let c2 = uploaded(&mut net, &mut f.owner, pics, BYTES);
    net.transport.controls.clear();
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(pics), json!({})));
    let mut ids: Vec<_> = deleted(&net.transport.controls)
        .iter()
        .map(|d| d.0)
        .collect();
    ids.sort();
    let mut want = vec![c1, c2];
    want.sort();
    assert_eq!(ids, want);
    assert!(
        !net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::RemoveFile(_))),
        "relay files have no bytes here to remove"
    );
}

#[test]
fn an_unposted_relay_upload_is_removed_and_taken_off_the_servers() {
    let mut net = net();
    let mut f = community(&mut net, "Loose", 0);
    let id = uploaded(&mut net, &mut f.owner, f.general, BYTES);
    net.transport.controls.clear();
    net.advance(24 * HOUR);
    assert_eq!(
        deleted(&net.transport.controls)
            .iter()
            .map(|d| d.0)
            .collect::<Vec<_>>(),
        [id]
    );
    // Idle that long, the owner reads its stream (lazy sync, §10.5).
    let page = ok(&f.owner.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 50}),
    ));
    let told: Vec<_> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "attachment.updated")
        .collect();
    assert_eq!(told.last().unwrap()["body"]["availability"], "removed");
}

#[test]
fn relay_uploads_count_toward_the_members_attachment_rate_limit() {
    let mut net = net();
    let mut f = community(&mut net, "Rate", 1);
    let ch = f.general;
    let mut refused = None;
    for _ in 0..20 {
        let r = upload(
            &mut net,
            &mut f.members[0],
            ch,
            BYTES,
            &description(SERVER, 600),
        );
        if r["error"]["code"] == "RATE_LIMITED" {
            refused = Some(r);
            break;
        }
    }
    let r = refused.expect("the member's attachment bucket ran out");
    assert_eq!(r["error"]["category"], "attachments");
}

#[test]
fn the_welcome_announces_the_relay_lifetime_and_whether_the_host_keeps_files() {
    let mut net = net();
    let w = net.connect("m").hello(&mut net, None);
    assert_eq!(w["attachments"]["relay_ttl_s"], 46 * 3_600);
    assert_eq!(w["attachments"]["keep"], true);
}
