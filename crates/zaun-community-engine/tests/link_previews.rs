//! Link previews a person sends (specification §8.5 "Link previews"): one `type: "link"`
//! embed per message, made by the sender's client, needing `EMBED_LINKS`, previewing a link of
//! the content, with only its own fields and an image of the message's own attachments; an
//! edit may remove it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_engine::transport::{FileRef, Inbound};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, RoleId};

const BYTES: &[u8] = b"a preview picture";

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    })
}

/// Lets member `i` of `f` keep its uploads in the general channel, so its picture is stored.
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

fn send(who: &mut Client, net: &mut Net, ch: ChannelId, body: Value) -> Value {
    net.clock.advance(1_000);
    who.call(net, "message.send", Some(ch), body)
}

fn edit(who: &mut Client, net: &mut Net, ch: ChannelId, id: &Value, mut body: Value) -> Value {
    body["message_id"] = id.clone();
    who.call(net, "message.edit", Some(ch), body)
}

fn refused(resp: &Value, code_: &str, field: &str) {
    assert_eq!(code(resp), code_, "{resp}");
    assert_eq!(resp["error"]["field"], field, "{resp}");
}

fn preview() -> Value {
    json!({"type": "link", "url": "https://example.com/post", "title": "A post",
        "description": "What the page says.", "site_name": "Example", "color": 0x33_66_99})
}

fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<Value> {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 100})));
    page["messages"].as_array().unwrap().clone()
}

#[test]
fn a_person_s_link_preview_with_its_picture_reaches_readers_and_history() {
    let mut net = net();
    let mut f = community(&mut net, "Preview", 2);
    keeps_files(&mut net, &mut f, 0);
    let ch = f.general;
    let m = &mut f.members[0];
    let pic = stored(&mut net, m, ch, "image/png");
    let mut embed = preview();
    embed["image"] = json!(pic);
    embed["large"] = json!(true);
    // The host and an empty path compare as a reader reads them; `<…>` and a full stop around
    // the link in the text are not part of it.
    embed["url"] = json!("https://EXAMPLE.com/post");
    let body = json!({"content": "look: <https://example.com/post>.", "attachments": [pic],
        "embeds": [embed]});
    let sent = ok(&send(m, &mut net, ch, body));
    let reader = &mut f.members[1];
    reader.pull(&mut net);
    let created = reader.events_of("message.created").pop().unwrap();
    assert_eq!(created["body"]["embeds"], json!([embed]));
    let stored = history(&mut net, reader, ch);
    let shown = stored
        .iter()
        .find(|x| x["message_id"] == sent["message_id"])
        .unwrap();
    assert_eq!(shown["embeds"], json!([embed]));
    assert_eq!(shown["embeds"][0]["type"], "link");
    // A link that ends in a bracket of its own, and one inside brackets.
    for (content, url) in [
        (
            "see https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        ),
        ("(https://example.com/a)", "https://example.com/a"),
    ] {
        let mut embed = preview();
        embed["url"] = json!(url);
        ok(&send(
            &mut f.members[0],
            &mut net,
            ch,
            json!({"content": content, "embeds": [embed]}),
        ));
    }
    // A video names its provider and id, never an address; the link must be that site's.
    let mut video = preview();
    video["url"] = json!("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    video["video"] = json!({"kind": "youtube", "id": "dQw4w9WgXcQ"});
    let body = json!({"content": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "embeds": [video]});
    ok(&send(&mut f.members[0], &mut net, ch, body));
}

#[test]
fn a_person_s_other_embeds_are_refused() {
    let mut net = net();
    let mut f = community(&mut net, "Others", 1);
    let ch = f.general;
    let m = &mut f.members[0];
    let content = "https://example.com/post";
    // A rich embed, and two previews.
    for embeds in [
        json!([{"title": "rich"}]),
        json!([{"type": "rich", "title": "rich"}]),
        json!([preview(), preview()]),
    ] {
        let resp = send(
            m,
            &mut net,
            ch,
            json!({"content": content, "embeds": embeds}),
        );
        refused(&resp, "BAD_REQUEST", "embeds");
    }
    // A preview carries none of a bot embed's fields.
    for (key, value) in [
        ("fields", json!([{"name": "n", "value": "v"}])),
        ("author", json!({"name": "a"})),
        ("footer", json!({"text": "f"})),
        ("timestamp", json!(1)),
        ("thumbnail", json!(AttachmentId::random().unwrap())),
    ] {
        let mut embed = preview();
        embed[key] = value;
        let resp = send(
            m,
            &mut net,
            ch,
            json!({"content": content, "embeds": [embed]}),
        );
        refused(&resp, "BAD_REQUEST", &format!("embeds.{key}"));
    }
    // And a bot embed carries none of a preview's.
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": content, "embeds": [{"title": "t", "site_name": "s"}]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.site_name");
    // A video of another site, or no video id at all.
    let mut other = preview();
    other["video"] = json!({"kind": "youtube", "id": "dQw4w9WgXcQ"});
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": content, "embeds": [other]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.video");
    let mut bad = preview();
    bad["url"] = json!("https://vimeo.com/1");
    bad["video"] = json!({"kind": "vimeo", "id": "https://evil.example/"});
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": "https://vimeo.com/1", "embeds": [bad]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.video.id");
    let page = ok(&m.call(&mut net, "message.history", Some(ch), json!({"limit": 10})));
    assert_eq!(page["messages"], json!([]));
}

#[test]
fn a_link_preview_needs_embed_links() {
    let mut net = net();
    let mut f = community(&mut net, "Links", 1);
    let ch = f.general;
    let deny = json!({"set": [{"target": {"t": "role", "c": RoleId::EVERYONE},
        "allow": "0", "deny": P::EMBED_LINKS.bits().to_string()}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));
    let resp = send(
        &mut f.members[0],
        &mut net,
        ch,
        json!({"content": "https://example.com/post", "embeds": [preview()]}),
    );
    assert_eq!(code(&resp), "FORBIDDEN", "{resp}");
    assert_eq!(
        resp["error"]["missing"],
        json!(P::EMBED_LINKS.bits().to_string())
    );
}

#[test]
fn a_link_preview_previews_a_link_of_the_content() {
    let mut net = net();
    let mut f = community(&mut net, "Content", 1);
    let ch = f.general;
    let m = &mut f.members[0];
    for content in [
        "no link here",
        "https://example.com/other",
        "http://example.com/post",
        "https://example.com/post/more",
        "https://example.com.evil/post",
    ] {
        let resp = send(
            m,
            &mut net,
            ch,
            json!({"content": content, "embeds": [preview()]}),
        );
        refused(&resp, "BAD_REQUEST", "embeds.url");
    }
    // A preview without a link is no preview.
    let mut bare = preview();
    bare.as_object_mut().unwrap().remove("url");
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": "https://example.com/post", "embeds": [bare]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.url");
}

#[test]
fn a_field_over_its_limit_is_refused() {
    let mut net = net();
    let mut f = community(&mut net, "Limits", 1);
    let ch = f.general;
    let m = &mut f.members[0];
    for (key, len, limit) in [
        ("description", 351, 350),
        ("site_name", 257, 256),
        ("title", 257, 256),
    ] {
        let mut embed = preview();
        embed[key] = json!("a".repeat(len));
        let resp = send(
            m,
            &mut net,
            ch,
            json!({"content": "https://example.com/post", "embeds": [embed]}),
        );
        assert_eq!(code(&resp), "PAYLOAD_TOO_LARGE", "{key}: {resp}");
        assert_eq!(resp["error"]["limit"], limit, "{key}: {resp}");
    }
    // At its limit it goes.
    let mut embed = preview();
    embed["description"] = json!("é".repeat(350));
    ok(&send(
        m,
        &mut net,
        ch,
        json!({"content": "https://example.com/post", "embeds": [embed]}),
    ));
}

#[test]
fn the_picture_is_an_image_attachment_of_the_message() {
    let mut net = net();
    let mut f = community(&mut net, "Picture", 1);
    keeps_files(&mut net, &mut f, 0);
    let ch = f.general;
    let m = &mut f.members[0];
    let pic = stored(&mut net, m, ch, "image/png");
    let text = stored(&mut net, m, ch, "text/plain");
    let content = "https://example.com/post";
    // Not attached to the message.
    let mut embed = preview();
    embed["image"] = json!(pic);
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": content, "embeds": [embed]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.image");
    // Attached, but no picture.
    embed["image"] = json!(text);
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": content, "attachments": [text], "embeds": [embed]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.image");
    // `large` describes a picture.
    let mut large = preview();
    large["large"] = json!(true);
    let resp = send(
        m,
        &mut net,
        ch,
        json!({"content": content, "embeds": [large]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds.large");
}

#[test]
fn an_edit_adds_keeps_or_removes_the_preview() {
    let mut net = net();
    let mut f = community(&mut net, "Edit", 1);
    let ch = f.general;
    let m = &mut f.members[0];
    let id = ok(&send(
        m,
        &mut net,
        ch,
        json!({"content": "https://example.com/post"}),
    ))["message_id"]
        .clone();
    ok(&edit(
        m,
        &mut net,
        ch,
        &id,
        json!({"content": "https://example.com/post", "embeds": [preview()]}),
    ));
    // Kept, it must still preview a link of the new text.
    let resp = edit(m, &mut net, ch, &id, json!({"content": "no link any more"}));
    refused(&resp, "BAD_REQUEST", "embeds.url");
    ok(&edit(
        m,
        &mut net,
        ch,
        &id,
        json!({"content": "still https://example.com/post"}),
    ));
    let shown = history(&mut net, m, ch);
    assert_eq!(shown[0]["embeds"], json!([preview()]));
    // Removing it is open to the author, as for any embed.
    ok(&edit(
        m,
        &mut net,
        ch,
        &id,
        json!({"content": "no link any more", "embeds": []}),
    ));
    let shown = history(&mut net, m, ch);
    assert!(shown[0].get("embeds").is_none(), "{}", shown[0]);
    // An edit may not turn it into another embed.
    let resp = edit(
        m,
        &mut net,
        ch,
        &id,
        json!({"content": "x", "embeds": [{"title": "rich"}]}),
    );
    refused(&resp, "BAD_REQUEST", "embeds");
}
