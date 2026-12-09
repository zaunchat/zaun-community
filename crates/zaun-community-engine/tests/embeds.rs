//! Message embeds (specification §8.5), sent by a bot member (embeds are for bots only, see
//! `embeds_bots_only.rs`): `message.send` → events → `message.history` → `message.edit` round
//! trips, `EMBED_LINKS`, pictures that must be image attachments of the same message, the
//! empty-content rule and removal with the message.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::Connection;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, mark_external_bot, ok};
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, RoleId};

const BYTES: &[u8] = b"a small picture";

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    })
}

/// Makes member `i` of `f` a bot.
fn bot(net: &Net, f: &Fixture, i: usize) {
    mark_external_bot(net, f.genesis.community_id, f.members[i].member.unwrap());
}

/// Lets member `i` of `f` keep its uploads in the general channel (`KEEP_FILES`), so its
/// pictures are stored on the host.
fn keeps_files(net: &mut Net, f: &mut Fixture, i: usize) {
    let m = f.members[i].member.unwrap();
    let body = json!({"set": [{"target": {"t": "member", "c": m},
        "allow": P::KEEP_FILES.bits().to_string(), "deny": "0"}], "remove": []});
    let ch = f.general;
    ok(&f
        .owner
        .call(net, "channel.permissions.update", Some(ch), body));
}

/// Uploads `BYTES` as `who` to `ch` declared as `mime`; returns the stored attachment's id.
fn stored(net: &mut Net, who: &mut Client, ch: ChannelId, mime: &str) -> AttachmentId {
    let body = ok(&who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "pic", "size": BYTES.len(), "mime": mime,
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(BYTES)), "keep": true}),
    ));
    let id: AttachmentId = serde_json::from_value(body["attachment_id"].clone()).unwrap();
    net.feed(Inbound::FileOffered {
        from: who.tref.clone(),
        offer: "offer".into(),
        caption: caption(id),
        size: BYTES.len() as u64,
    });
    net.feed(Inbound::FileReceived {
        file: FileRef {
            community: who.community.unwrap(),
            attachment: id,
        },
        size: BYTES.len() as u64,
        sha3_256: content_hash(BYTES),
    });
    net.transport.controls.clear();
    who.pull(net);
    id
}

/// The one message of the history page with `message_id`.
fn in_history(net: &mut Net, who: &mut Client, ch: ChannelId, id: &Value) -> Value {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 100})));
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| &m["message_id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} not in {page}"))
}

fn last_event(who: &mut Client, net: &mut Net, kind: &str) -> Value {
    who.pull(net);
    who.events_of(kind).pop().unwrap()["body"].clone()
}

fn stored_embeds(net: &Net, id: &Value) -> Option<String> {
    let id: zaun_community_protocol::ids::MessageId = serde_json::from_value(id.clone()).unwrap();
    Connection::open(&net.path)
        .unwrap()
        .query_row(
            "SELECT embeds FROM messages WHERE message_id = ?1",
            [id.as_bytes()],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn embeds_round_trip_through_send_events_history_and_edit() {
    let mut net = net();
    let mut f = community(&mut net, "Embeds", 2);
    bot(&net, &f, 0);
    keeps_files(&mut net, &mut f, 0);
    let ch = f.general;
    let img = stored(&mut net, &mut f.members[0], ch, "image/png");
    let other = stored(&mut net, &mut f.members[0], ch, "image/webp");
    let embed = json!({
        "title": "Release",
        "url": "https://example.org/r",
        "description": "notes",
        "color": 0x00AB_CDEF,
        "timestamp": 1_700_000_000_000_u64,
        "author": {"name": "bot", "icon": img},
        "image": img,
        "fields": [{"name": "a", "value": "b", "inline": true}],
    });
    let [author, reader] = f.members.as_mut_slice() else {
        unreachable!()
    };
    let sent = ok(&author.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "embeds": [embed], "attachments": [img]}),
    ));
    let id = sent["message_id"].clone();

    let created = last_event(reader, &mut net, "message.created");
    assert_eq!(created["content"], "");
    assert_eq!(created["embeds"], json!([embed]));
    let m = in_history(&mut net, reader, ch, &id);
    assert_eq!(m["embeds"], json!([embed]));
    assert_eq!(m["attachments"][0]["attachment_id"], json!(img));

    // Content only: the embeds stay, and the event does not mention them.
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "edited"}),
    ));
    let updated = last_event(reader, &mut net, "message.updated");
    assert_eq!(updated["content"], "edited");
    assert!(updated.get("embeds").is_none(), "{updated}");
    assert_eq!(
        in_history(&mut net, reader, ch, &id)["embeds"],
        json!([embed])
    );

    // New embeds replace the old ones, in the event and in history.
    let new = json!({"description": "second", "thumbnail": img});
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "edited", "embeds": [new]}),
    ));
    let updated = last_event(reader, &mut net, "message.updated");
    assert_eq!(updated["embeds"], json!([new]));
    let m = in_history(&mut net, reader, ch, &id);
    assert_eq!(m["embeds"], json!([new]));
    assert!(m["edited_at"].is_u64());

    // A picture must already be on the message: an upload that is not is refused.
    let foreign = author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "x", "embeds": [{"image": other}]}),
    );
    assert_eq!(code(&foreign), "BAD_REQUEST");
    assert_eq!(foreign["error"]["field"], "embeds.image");

    // They survive a restart.
    net.restart();
    let [author, reader] = f.members.as_mut_slice() else {
        unreachable!()
    };
    reader.hello(&mut net, None);
    assert_eq!(
        in_history(&mut net, reader, ch, &id)["embeds"],
        json!([new])
    );

    // `[]` removes them all; the attachment keeps the message non-empty.
    author.hello(&mut net, None);
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "", "embeds": []}),
    ));
    let updated = last_event(reader, &mut net, "message.updated");
    assert_eq!(updated["embeds"], json!([]));
    let m = in_history(&mut net, reader, ch, &id);
    assert!(m.get("embeds").is_none(), "{m}");
    assert_eq!(stored_embeds(&net, &id), None);
}

#[test]
fn an_edit_cannot_leave_a_message_empty_and_a_delete_removes_the_embeds() {
    let mut net = net();
    let mut f = community(&mut net, "Empty", 1);
    bot(&net, &f, 0);
    let ch = f.general;
    let author = &mut f.members[0];
    let id = ok(&author.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "embeds": [{"title": "only"}]}),
    ))["message_id"]
        .clone();
    // Empty content beside the stored embed is fine.
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": ""}),
    ));
    let empty = author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "", "embeds": []}),
    );
    assert_eq!(code(&empty), "BAD_REQUEST");
    assert_eq!(empty["error"]["field"], "content");
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "text now", "embeds": []}),
    ));
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "text", "embeds": [{"title": "back"}]}),
    ));
    assert!(stored_embeds(&net, &id).unwrap().contains("back"));
    ok(&author.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": id}),
    ));
    assert_eq!(stored_embeds(&net, &id), None);

    // Without an attachment or an embed, empty content is still refused.
    let bare = author.call(&mut net, "message.send", Some(ch), json!({"content": ""}));
    assert_eq!(code(&bare), "BAD_REQUEST");
}

#[test]
fn embeds_need_embed_links_but_removing_them_does_not() {
    let mut net = net();
    let mut f = community(&mut net, "Links", 1);
    bot(&net, &f, 0);
    let ch = f.general;
    let member = &mut f.members[0];
    let id = ok(&member.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "hi", "embeds": [{"title": "allowed"}]}),
    ))["message_id"]
        .clone();

    let deny = json!({"set": [{"target": {"t": "role", "c": RoleId::EVERYONE},
        "allow": "0", "deny": P::EMBED_LINKS.bits().to_string()}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));

    let member = &mut f.members[0];
    let refused = member.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "hi", "embeds": [{"title": "t"}]}),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(
        refused["error"]["missing"],
        P::EMBED_LINKS.bits().to_string()
    );
    ok(&member.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "plain"}),
    ));

    let refused = member.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "hi", "embeds": [{"title": "new"}]}),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(
        refused["error"]["missing"],
        P::EMBED_LINKS.bits().to_string()
    );
    // Content-only edits and removing the embeds need no bit.
    ok(&member.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "still"}),
    ));
    ok(&member.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "still", "embeds": []}),
    ));
}

#[test]
fn embed_pictures_are_image_attachments_of_the_message() {
    let mut net = net();
    let mut f = community(&mut net, "Pictures", 1);
    bot(&net, &f, 0);
    keeps_files(&mut net, &mut f, 0);
    let ch = f.general;
    let png = stored(&mut net, &mut f.members[0], ch, "image/png");
    let pdf = stored(&mut net, &mut f.members[0], ch, "application/pdf");
    let svg = stored(&mut net, &mut f.members[0], ch, "image/svg+xml");
    let author = &mut f.members[0];
    let send = |author: &mut Client, net: &mut Net, embed: Value, files: Value| {
        author.call(
            net,
            "message.send",
            Some(ch),
            json!({"content": "", "embeds": [embed], "attachments": files}),
        )
    };
    // Not listed in the message's attachments: refused before anything is stored.
    let unlisted = send(author, &mut net, json!({"image": png}), json!([]));
    assert_eq!(code(&unlisted), "BAD_REQUEST");
    assert_eq!(unlisted["error"]["field"], "embeds.image");
    // Listed, but not a picture a client can show without loading anything else.
    let doc = send(author, &mut net, json!({"thumbnail": pdf}), json!([pdf]));
    assert_eq!(code(&doc), "BAD_REQUEST");
    assert_eq!(doc["error"]["field"], "embeds.thumbnail");
    let vector = send(
        author,
        &mut net,
        json!({"footer": {"text": "t", "icon": svg}}),
        json!([svg]),
    );
    assert_eq!(code(&vector), "BAD_REQUEST");
    assert_eq!(vector["error"]["field"], "embeds.footer.icon");
    // A link instead of a picture never parses.
    let remote = send(
        author,
        &mut net,
        json!({"image": "https://example.org/a.png"}),
        json!([]),
    );
    assert_eq!(code(&remote), "BAD_REQUEST");
    // A plain-http title link is refused.
    let http = send(
        author,
        &mut net,
        json!({"title": "t", "url": "http://example.org"}),
        json!([]),
    );
    assert_eq!(code(&http), "BAD_REQUEST");
    assert_eq!(http["error"]["field"], "embeds.url");
    // The refused sends left the uploads free for a valid one.
    ok(&send(
        author,
        &mut net,
        json!({"image": png}),
        json!([png, pdf]),
    ));
}

#[test]
fn the_host_announces_embeds() {
    let mut net = net();
    let mut c = net.connect("probe");
    let welcome = ok(&c.call(
        &mut net,
        "session.hello",
        None,
        json!({"versions": {"min": 1, "max": 1},
            "client_nonce": zaun_community_protocol::ids::Nonce::random().unwrap(),
            "capabilities": ["frag", "embeds"], "community_id": null}),
    ));
    assert_eq!(welcome["capabilities"], json!(["frag", "embeds"]));
}

#[test]
fn an_embed_only_message_can_be_reported() {
    let mut net = net();
    let mut f = community(&mut net, "Report", 1);
    bot(&net, &f, 0);
    let ch = f.general;
    let id = ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "embeds": [{"title": "spam"}]}),
    ))["message_id"]
        .clone();
    let body = json!({"category": {"t": "harassment"}, "description": "spam",
        "target": {"t": "message", "c": id}, "evidence_message_ids": [id]});
    let rid = ok(&f.owner.call(&mut net, "report.create", None, body))["report_id"].clone();
    let report = ok(&f
        .owner
        .call(&mut net, "report.get", None, json!({"report_id": rid})));
    // The evidence keeps the embeds as well as the (empty) content, even after a delete.
    assert_eq!(report["evidence"][0]["content_snapshot"], "", "{report}");
    assert_eq!(
        report["evidence"][0]["embeds_snapshot"],
        json!([{"title": "spam"}])
    );
    ok(&f.members[0].call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": id}),
    ));
    let report = ok(&f
        .owner
        .call(&mut net, "report.get", None, json!({"report_id": rid})));
    assert_eq!(
        report["evidence"][0]["embeds_snapshot"],
        json!([{"title": "spam"}])
    );
}
