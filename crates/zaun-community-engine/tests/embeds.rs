//! Message embeds (specification §8.5): `message.send` → events → `message.history` →
//! `message.edit` round trips, `EMBED_LINKS`, pictures that must be image attachments of the
//! same message, the empty-content rule and removal with the message.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use rusqlite::Connection;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, RoleId};
use zaun_community_protocol::limits::{MAX_COMMAND, MESSAGE_JSON_MAX};

const BYTES: &[u8] = b"a small picture";

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    })
}

/// Uploads `BYTES` as `who` to `ch` declared as `mime`; returns the stored attachment's id.
fn stored(net: &mut Net, who: &mut Client, ch: ChannelId, mime: &str) -> AttachmentId {
    let body = ok(&who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "pic", "size": BYTES.len(), "mime": mime,
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(BYTES))}),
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
    let mut f = community(&mut net, "Embeds", 1);
    let ch = f.general;
    let img = stored(&mut net, &mut f.owner, ch, "image/png");
    let other = stored(&mut net, &mut f.owner, ch, "image/webp");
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
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "embeds": [embed], "attachments": [img]}),
    ));
    let id = sent["message_id"].clone();

    let reader = &mut f.members[0];
    let created = last_event(reader, &mut net, "message.created");
    assert_eq!(created["content"], "");
    assert_eq!(created["embeds"], json!([embed]));
    let m = in_history(&mut net, reader, ch, &id);
    assert_eq!(m["embeds"], json!([embed]));
    assert_eq!(m["attachments"][0]["attachment_id"], json!(img));

    // Content only: the embeds stay, and the event does not mention them.
    let owner = &mut f.owner;
    ok(&owner.call(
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
    ok(&owner.call(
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
    let foreign = owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "x", "embeds": [{"image": other}]}),
    );
    assert_eq!(code(&foreign), "BAD_REQUEST");
    assert_eq!(foreign["error"]["field"], "embeds.image");

    // They survive a restart.
    net.restart();
    let reader = &mut f.members[0];
    reader.hello(&mut net, None);
    assert_eq!(
        in_history(&mut net, reader, ch, &id)["embeds"],
        json!([new])
    );

    // `[]` removes them all; the attachment keeps the message non-empty.
    let owner = &mut f.owner;
    owner.hello(&mut net, None);
    ok(&owner.call(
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
    let mut f = community(&mut net, "Empty", 0);
    let ch = f.general;
    let owner = &mut f.owner;
    let id = ok(&owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "embeds": [{"title": "only"}]}),
    ))["message_id"]
        .clone();
    // Empty content beside the stored embed is fine.
    ok(&owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": ""}),
    ));
    let empty = owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "", "embeds": []}),
    );
    assert_eq!(code(&empty), "BAD_REQUEST");
    assert_eq!(empty["error"]["field"], "content");
    ok(&owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "text now", "embeds": []}),
    ));
    ok(&owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "text", "embeds": [{"title": "back"}]}),
    ));
    assert!(stored_embeds(&net, &id).unwrap().contains("back"));
    ok(&owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": id}),
    ));
    assert_eq!(stored_embeds(&net, &id), None);

    // Without an attachment or an embed, empty content is still refused.
    let bare = owner.call(&mut net, "message.send", Some(ch), json!({"content": ""}));
    assert_eq!(code(&bare), "BAD_REQUEST");
}

#[test]
fn embeds_need_embed_links_but_removing_them_does_not() {
    let mut net = net();
    let mut f = community(&mut net, "Links", 1);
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
    let mut f = community(&mut net, "Pictures", 0);
    let ch = f.general;
    let png = stored(&mut net, &mut f.owner, ch, "image/png");
    let pdf = stored(&mut net, &mut f.owner, ch, "application/pdf");
    let svg = stored(&mut net, &mut f.owner, ch, "image/svg+xml");
    let owner = &mut f.owner;
    let send = |owner: &mut Client, net: &mut Net, embed: Value, files: Value| {
        owner.call(
            net,
            "message.send",
            Some(ch),
            json!({"content": "", "embeds": [embed], "attachments": files}),
        )
    };
    // Not listed in the message's attachments: refused before anything is stored.
    let unlisted = send(owner, &mut net, json!({"image": png}), json!([]));
    assert_eq!(code(&unlisted), "BAD_REQUEST");
    assert_eq!(unlisted["error"]["field"], "embeds.image");
    // Listed, but not a picture a client can show without loading anything else.
    let doc = send(owner, &mut net, json!({"thumbnail": pdf}), json!([pdf]));
    assert_eq!(code(&doc), "BAD_REQUEST");
    assert_eq!(doc["error"]["field"], "embeds.thumbnail");
    let vector = send(
        owner,
        &mut net,
        json!({"footer": {"text": "t", "icon": svg}}),
        json!([svg]),
    );
    assert_eq!(code(&vector), "BAD_REQUEST");
    assert_eq!(vector["error"]["field"], "embeds.footer.icon");
    // A link instead of a picture never parses.
    let remote = send(
        owner,
        &mut net,
        json!({"image": "https://example.org/a.png"}),
        json!([]),
    );
    assert_eq!(code(&remote), "BAD_REQUEST");
    // A plain-http title link is refused.
    let http = send(
        owner,
        &mut net,
        json!({"title": "t", "url": "http://example.org"}),
        json!([]),
    );
    assert_eq!(code(&http), "BAD_REQUEST");
    assert_eq!(http["error"]["field"], "embeds.url");
    // The refused sends left the uploads free for a valid one.
    ok(&send(
        owner,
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

/// A `message.send` body as close to the command limit as `content` allows: ten embeds with
/// all 6 000 scalars of embed text, mostly control characters (6 JSON bytes each), and links
/// long enough to fill the envelope.
fn largest_send(who: &Client, ch: ChannelId, content: &str) -> Value {
    let body = |link: usize| {
        let embed = json!({
            "title": "\u{1}".repeat(256),
            "description": "\u{1}".repeat(343),
            "url": format!("https://example.org/{}", "a".repeat(link)),
            "author": {"name": "a", "url": format!("https://example.org/{}", "b".repeat(link))},
        });
        json!({"content": content, "embeds": vec![embed; 10]})
    };
    let size = |b: &Value| {
        who.envelope(
            "message.send",
            zaun_community_protocol::ids::RequestId::random().unwrap(),
            who.community,
            Some(ch),
            b,
        )
        .len()
    };
    let link = (MAX_COMMAND - 64 - size(&body(0))) / 20;
    let full = body(link);
    assert!(size(&full) <= MAX_COMMAND && size(&full) > MAX_COMMAND - 128);
    full
}

#[test]
fn history_pages_of_the_largest_messages_fit_a_frame_and_page_on() {
    let mut net = net();
    let mut f = community(&mut net, "Big", 0);
    let ch = f.general;
    let owner = &mut f.owner;
    let big_content = "\u{1}".repeat(4_000);
    let mut sent = Vec::new();
    for i in 0..8 {
        let body = if i % 3 == 2 {
            json!({"content": format!("small {i}")})
        } else {
            largest_send(owner, ch, &big_content)
        };
        sent.push(ok(&owner.call(&mut net, "message.send", Some(ch), body))["message_id"].clone());
        net.advance(1_100);
    }

    // Newest first with `before`, then oldest first with `after`: every page fits a frame
    // (no INTERNAL), holds at least one message, and the cursor reaches every message.
    for ascending in [false, true] {
        let mut seen: Vec<(u64, Value)> = Vec::new();
        // `after: 0` starts from the oldest; no cursor starts from the newest.
        let mut cursor: Option<u64> = ascending.then_some(0);
        let mut pages = 0;
        loop {
            let mut body = json!({"limit": 100});
            if let Some(c) = cursor {
                body[if ascending { "after" } else { "before" }] = json!(c);
            }
            let page = ok(&owner.call(&mut net, "message.history", Some(ch), body));
            pages += 1;
            let messages = page["messages"].as_array().unwrap();
            assert!(!messages.is_empty(), "{page}");
            let seqs: Vec<u64> = messages
                .iter()
                .map(|m| m["sequence"].as_u64().unwrap())
                .collect();
            assert!(
                seqs.windows(2).all(|w| w[0] < w[1]),
                "ascending within a page"
            );
            for m in messages {
                seen.push((m["sequence"].as_u64().unwrap(), m["message_id"].clone()));
            }
            cursor = Some(if ascending {
                seqs[seqs.len() - 1]
            } else {
                seqs[0]
            });
            if page["has_more"] == false {
                break;
            }
            assert!(pages < 20, "no progress");
        }
        // Two of the largest messages never share a page, so the pages were cut by size.
        assert!(pages >= 5, "{pages} pages");
        seen.sort_by_key(|(s, _)| *s);
        let ids: Vec<Value> = seen.into_iter().map(|(_, id)| id).collect();
        assert_eq!(ids, sent, "ascending = {ascending}");
    }
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn an_edit_cannot_push_a_message_past_the_json_limit() {
    let mut net = net();
    let mut f = community(&mut net, "Edit", 0);
    let ch = f.general;
    let owner = &mut f.owner;
    let body = largest_send(owner, ch, "x");
    let id = ok(&owner.call(&mut net, "message.send", Some(ch), body))["message_id"].clone();
    // The stored embeds take almost all of `MESSAGE_JSON_MAX`; a long content on top would not
    // fit a history page any more.
    let long = owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "\u{1}".repeat(4_000)}),
    );
    assert_eq!(code(&long), "PAYLOAD_TOO_LARGE");
    assert_eq!(long["error"]["limit"], MESSAGE_JSON_MAX);
    ok(&owner.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "short"}),
    ));
}
