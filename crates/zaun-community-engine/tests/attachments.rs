//! Attachments (specification §8.5): declared uploads, file offers and results from the
//! transport, `message.send` with attachments, downloads, limits, expiry and removal of the
//! bytes on every delete path.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::transport::{Control, FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::command::object::UploadFailure;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId};

const BYTES: &[u8] = b"a small picture";

fn net_with(limits: Option<AttachmentLimits>) -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: limits,
        ..EngineConfig::default()
    })
}

fn limits() -> AttachmentLimits {
    AttachmentLimits {
        member_downloads: 1,
        ..AttachmentLimits::default()
    }
}

fn b64(bytes: &[u8]) -> String {
    zaun_community_protocol::b64::encode(bytes)
}

fn declare(net: &mut Net, who: &mut Client, ch: ChannelId, bytes: &[u8]) -> Value {
    who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "cat.png", "size": bytes.len(), "mime": "image/png",
            "sha3_256": b64(&content_hash(bytes)), "keep": true}),
    )
}

fn id_of(body: &Value) -> AttachmentId {
    serde_json::from_value(body["attachment_id"].clone()).unwrap()
}

fn file_of(who: &Client, id: AttachmentId) -> FileRef {
    FileRef {
        community: who.community.unwrap(),
        attachment: id,
    }
}

fn offer(net: &mut Net, who: &Client, id: AttachmentId, size: usize) {
    net.feed(Inbound::FileOffered {
        from: who.tref.clone(),
        offer: "offer-1".into(),
        caption: caption(id),
        size: size as u64,
    });
}

fn take_controls(net: &mut Net) -> Vec<Control> {
    std::mem::take(&mut net.transport.controls)
}

/// Uploads `BYTES` as `who` to `ch` and returns the stored attachment's id.
fn stored(net: &mut Net, who: &mut Client, ch: ChannelId) -> AttachmentId {
    let id = id_of(&ok(&declare(net, who, ch, BYTES)));
    offer(net, who, id, BYTES.len());
    net.feed(Inbound::FileReceived {
        file: file_of(who, id),
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    take_controls(net);
    who.pull(net);
    id
}

#[test]
fn an_upload_is_stored_attached_downloaded_and_removed_with_its_message() {
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Files", 1);
    let ch = f.general;
    let id = id_of(&ok(&declare(&mut net, &mut f.owner, ch, BYTES)));
    let file = file_of(&f.owner, id);
    take_controls(&mut net);

    // Only the uploader's own offer with the declared size is received.
    let member = f.members[0].tref.clone();
    net.feed(Inbound::FileOffered {
        from: member,
        offer: "x".into(),
        caption: caption(id),
        size: BYTES.len() as u64,
    });
    offer(&mut net, &f.owner, id, BYTES.len() + 1);
    net.feed(Inbound::FileOffered {
        from: f.owner.tref.clone(),
        offer: "y".into(),
        caption: "a holiday photo".into(),
        size: BYTES.len() as u64,
    });
    assert!(take_controls(&mut net).is_empty());
    offer(&mut net, &f.owner, id, BYTES.len());
    assert_eq!(
        take_controls(&mut net),
        [Control::ReceiveFile {
            from: f.owner.tref.clone(),
            offer: "offer-1".into(),
            file,
        }]
    );
    // A second offer of the same upload is not received twice.
    offer(&mut net, &f.owner, id, BYTES.len());
    assert!(take_controls(&mut net).is_empty());

    // Not on a message before it is stored.
    let early = f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "look", "attachments": [id]}),
    );
    assert_eq!(code(&early), "CONFLICT");

    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    f.owner.pull(&mut net);
    let updated = f.owner.events_of("attachment.updated");
    assert_eq!(updated.len(), 1, "{updated:?}");
    assert_eq!(updated[0]["body"]["availability"], "stored");
    assert_eq!(updated[0]["stream"], "member");

    // Another member cannot use someone else's upload.
    let stolen = f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "mine", "attachments": [id]}),
    );
    assert_eq!(code(&stolen), "NOT_FOUND");

    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "look", "attachments": [id]}),
    ));
    // Posted: its upload to the file servers may start before anyone downloads it.
    assert_eq!(take_controls(&mut net), [Control::PrepareFile(file)]);
    let again = f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "twice", "attachments": [id]}),
    );
    assert_eq!(code(&again), "CONFLICT");

    let reader = &mut f.members[0];
    reader.pull(&mut net);
    let created = reader.events_of("message.created");
    let look = created
        .iter()
        .find(|e| e["body"]["content"] == "look")
        .unwrap();
    assert_eq!(look["body"]["attachments"][0]["attachment_id"], json!(id));
    assert_eq!(look["body"]["attachments"][0]["size"], BYTES.len());
    let history = ok(&reader.call(&mut net, "message.history", Some(ch), json!({"limit": 10})));
    let message_id = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"] == "look")
        .map(|m| m["message_id"].clone())
        .unwrap();
    let in_history = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"] == "look")
        .unwrap();
    assert_eq!(in_history["attachments"][0]["name"], "cat.png");

    // Download: the object, then the file on the reader's connection after the response.
    let got = ok(&reader.call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    ));
    assert_eq!(got["sha3_256"], b64(&content_hash(BYTES)));
    assert_eq!(
        take_controls(&mut net),
        [Control::SendFile {
            to: reader.tref.clone(),
            file,
            caption: caption(id),
            relay: None,
        }]
    );
    // One download at a time per member (the test limit), until the transport reports back.
    let busy = reader.call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    );
    assert_eq!(code(&busy), "CONFLICT");
    net.feed(Inbound::FileSent {
        to: reader.tref.clone(),
        file,
    });
    ok(&reader.call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    ));
    take_controls(&mut net);

    // Deleting the message removes the attachment and its bytes.
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": message_id}),
    ));
    assert!(take_controls(&mut net).contains(&Control::RemoveFile(file)));
    let gone = f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    );
    assert_eq!(code(&gone), "NOT_FOUND");
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn a_file_that_does_not_match_fails_and_the_uploader_is_told_why() {
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Mismatch", 0);
    let ch = f.general;
    let id = id_of(&ok(&declare(&mut net, &mut f.owner, ch, BYTES)));
    let file = file_of(&f.owner, id);
    offer(&mut net, &f.owner, id, BYTES.len());
    take_controls(&mut net);
    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(b"something else"),
    });
    assert_eq!(take_controls(&mut net), [Control::RemoveFile(file)]);
    f.owner.pull(&mut net);
    let updated = f.owner.events_of("attachment.updated");
    assert_eq!(updated[0]["body"]["availability"], "failed");
    assert_eq!(updated[0]["body"]["failure"], "mismatch");
    // A file nobody waits for (late, or never asked for) is removed too.
    net.feed(Inbound::FileReceived {
        file,
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    assert_eq!(take_controls(&mut net), [Control::RemoveFile(file)]);
}

#[test]
fn uploads_expire_and_unattached_files_go_after_the_attach_window() {
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Expiry", 0);
    let ch = f.general;
    let waiting = id_of(&ok(&declare(&mut net, &mut f.owner, ch, BYTES)));
    let kept = stored(&mut net, &mut f.owner, ch);
    net.advance(limits().upload_window_ms + 1);
    assert_eq!(
        take_controls(&mut net),
        [Control::RemoveFile(file_of(&f.owner, waiting))]
    );
    // Idle that long, the owner is not pushed to (lazy sync, §10.5): it reads its stream.
    let page = ok(&f.owner.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 50}),
    ));
    let failed: Vec<_> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "attachment.updated" && e["body"]["availability"] == "failed")
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["body"]["failure"], "not_received");
    net.advance(limits().attach_window_ms);
    assert_eq!(
        take_controls(&mut net),
        [Control::RemoveFile(file_of(&f.owner, kept))]
    );
    // A stored file nobody attached was the uploader's to post: it is `removed`, no failure.
    let page = ok(&f.owner.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 50}),
    ));
    let removed: Vec<_> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "attachment.updated" && e["body"]["availability"] == "removed")
        .collect();
    assert_eq!(removed.len(), 1);
    assert!(removed[0]["body"].get("failure").is_none());
}

#[test]
fn a_refused_or_failed_transfer_tells_the_uploader_the_reason() {
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Refused", 0);
    let ch = f.general;
    for reason in [UploadFailure::FileServer, UploadFailure::Transfer] {
        let id = id_of(&ok(&declare(&mut net, &mut f.owner, ch, BYTES)));
        let file = file_of(&f.owner, id);
        offer(&mut net, &f.owner, id, BYTES.len());
        take_controls(&mut net);
        net.feed(Inbound::FileFailed { file, reason });
        // The upload is gone: its quota and transfer slot are free, and it cannot be posted.
        let post = f.owner.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({"content": "pic", "attachments": [id]}),
        );
        assert_eq!(code(&post), "NOT_FOUND");
    }
    f.owner.pull(&mut net);
    let failures: Vec<_> = f
        .owner
        .events_of("attachment.updated")
        .iter()
        .map(|e| {
            (
                e["body"]["availability"].clone(),
                e["body"]["failure"].clone(),
            )
        })
        .collect();
    assert_eq!(
        failures,
        [
            (json!("failed"), json!("file_server")),
            (json!("failed"), json!("transfer")),
        ]
    );
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn the_welcome_tells_members_the_file_servers_and_the_size_limit() {
    let servers =
        vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(limits()),
        file_servers: servers.clone(),
        ..EngineConfig::default()
    });
    let welcome = net.connect("m").hello(&mut net, None);
    assert_eq!(welcome["attachments"]["max_bytes"], limits().max_bytes);
    assert_eq!(welcome["attachments"]["file_servers"], json!(servers));
    // A host without attachments says nothing.
    let mut none = net_with(None);
    let welcome = none.connect("m").hello(&mut none, None);
    assert!(welcome.get("attachments").is_none());
}

#[test]
fn deleting_the_channel_removes_its_files() {
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Cascade", 0);
    let created = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"name": "pics", "kind": {"t": "text"}}),
    ));
    let ch: ChannelId = serde_json::from_value(created["channel_id"].clone()).unwrap();
    let on_message = stored(&mut net, &mut f.owner, ch);
    let loose = stored(&mut net, &mut f.owner, ch);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "pic", "attachments": [on_message]}),
    ));
    take_controls(&mut net);
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(ch), json!({})));
    let mut removed: Vec<_> = take_controls(&mut net)
        .into_iter()
        .filter(|c| matches!(c, Control::RemoveFile(_)))
        .collect();
    removed.sort_by_key(|c| format!("{c:?}"));
    let mut want = vec![
        Control::RemoveFile(file_of(&f.owner, on_message)),
        Control::RemoveFile(file_of(&f.owner, loose)),
    ];
    want.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(removed, want);
}

#[test]
fn limits_and_hosts_without_file_servers() {
    let mut net = net_with(None);
    let mut f = community(&mut net, "NoFiles", 0);
    let ch = f.general;
    let refused = declare(&mut net, &mut f.owner, ch, BYTES);
    assert_eq!(code(&refused), "UNSUPPORTED_FEATURE");

    let mut net = net_with(Some(AttachmentLimits {
        max_bytes: 4,
        community_bytes: 40,
        transfers: 2,
        ..limits()
    }));
    let mut f = community(&mut net, "Limits", 1);
    let ch = f.general;
    let big = declare(&mut net, &mut f.owner, ch, BYTES);
    assert_eq!(code(&big), "PAYLOAD_TOO_LARGE");
    ok(&declare(&mut net, &mut f.owner, ch, b"abcd"));
    ok(&declare(&mut net, &mut f.owner, ch, b"efgh"));
    // Two uploads in progress fill the host's two transfer slots.
    let full = declare(&mut net, &mut f.owner, ch, b"ijkl");
    assert_eq!(code(&full), "CONFLICT");
    // A download needs a readable message: an unknown id is not found.
    let unknown = f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": AttachmentId::random().unwrap()}),
    );
    assert_eq!(code(&unknown), "NOT_FOUND");
}

#[test]
fn a_posted_file_is_prepared_once_and_every_download_is_still_checked() {
    use zaun_community_protocol::bits::Permissions as P;
    let mut net = net_with(Some(limits()));
    let mut f = community(&mut net, "Prepared", 2);
    let ch = f.general;
    let id = stored(&mut net, &mut f.owner, ch);
    let file = file_of(&f.owner, id);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "clip", "attachments": [id]}),
    ));
    // One prepare per posted file; downloads then send from that one upload.
    assert_eq!(take_controls(&mut net), [Control::PrepareFile(file)]);
    for reader in &mut f.members {
        ok(&reader.call(
            &mut net,
            "attachment.download",
            Some(ch),
            json!({"attachment_id": id}),
        ));
        assert_eq!(
            take_controls(&mut net),
            [Control::SendFile {
                to: reader.tref.clone(),
                file,
                caption: caption(id),
                relay: None,
            }]
        );
        net.feed(Inbound::FileSent {
            to: reader.tref.clone(),
            file,
        });
    }

    // Read access revoked for one member: the prepared upload sends that member nothing.
    let m0 = f.members[0].member.unwrap();
    let hide = json!({
        "set": [{ "target": { "t": "member", "c": m0 }, "allow": "0",
                  "deny": P::VIEW_CHANNEL.bits().to_string() }],
        "remove": [],
    });
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), hide));
    take_controls(&mut net);
    let denied = f.members[0].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    );
    assert_eq!(code(&denied), "NOT_FOUND");
    assert!(take_controls(&mut net).is_empty());

    // The message deleted: the upload is dropped with the bytes, and nobody gets it again.
    let history = ok(&f
        .owner
        .call(&mut net, "message.history", Some(ch), json!({"limit": 5})));
    let message_id = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"] == "clip")
        .map(|m| m["message_id"].clone())
        .unwrap();
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": message_id}),
    ));
    assert!(take_controls(&mut net).contains(&Control::RemoveFile(file)));
    let gone = f.members[1].call(
        &mut net,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": id}),
    );
    assert_eq!(code(&gone), "NOT_FOUND");
    assert!(take_controls(&mut net).is_empty());
    assert!(net.engine.take_diagnostics().is_empty());
}
