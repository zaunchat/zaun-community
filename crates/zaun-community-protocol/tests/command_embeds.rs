//! Message embeds (specification §8.5): limits, links, pictures and the empty-content rule of
//! `message.send` and `message.edit`, and their wire shape.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::object::{Embed, Message};
use zaun_community_protocol::command::{BodyError, Command, message};
use zaun_community_protocol::event::MessageUpdated;

const MSG: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn id(n: u8) -> String {
    zaun_community_protocol::b64::encode(&[n; 16])
}

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn ok(name: &str, body: &Value) {
    if let Err(e) = parse(name, body) {
        panic!("{name} {body}: {e:?}");
    }
}

fn too_large(name: &str, body: &Value, field: &str, limit: u64) {
    let want = BodyError::PayloadTooLarge {
        field: field.into(),
        limit,
    };
    assert_eq!(parse(name, body).err(), Some(want), "{name} {body}");
}

fn bad(name: &str, body: &Value, field: &str) {
    match parse(name, body) {
        Err(BodyError::BadRequest { field: Some(f), .. }) if f == field => {}
        other => panic!("{name} {body}: expected BAD_REQUEST({field}), got {other:?}"),
    }
}

/// `message.send` with `embeds` and no content.
fn send(embeds: Value) -> Value {
    json!({"content": "", "embeds": embeds})
}

/// `message.edit` with `embeds`.
fn edit(embeds: Value) -> Value {
    json!({"message_id": MSG, "content": "", "embeds": embeds})
}

/// Both commands accept, or refuse with `check`, the same embeds.
fn both(embeds: &Value, check: impl Fn(&str, &Value)) {
    check("message.send", &send(embeds.clone()));
    check("message.edit", &edit(embeds.clone()));
}

#[test]
fn a_full_embed_is_accepted_and_round_trips() {
    let (image, thumb, avatar, badge) = (id(1), id(2), id(3), id(4));
    let embed = json!({
        "title": "Release 1.2",
        "description": "Notes",
        "url": "https://example.org/releases/1.2?x=1#top",
        "color": 0x00FF_FFFF,
        "timestamp": 1_700_000_000_000_u64,
        "author": {"name": "Zaun", "url": "https://example.org", "icon": avatar},
        "footer": {"text": "posted by a bot", "icon": badge},
        "image": image,
        "thumbnail": thumb,
        "fields": [{"name": "a", "value": "b", "inline": true}, {"name": "c", "value": "d"}],
    });
    let body =
        json!({"content": "", "embeds": [embed], "attachments": [image, thumb, avatar, badge]});
    let Command::MessageSend(parsed) = parse("message.send", &body).unwrap() else {
        panic!("not a message.send");
    };
    assert_eq!(parsed.embeds.len(), 1);
    assert!(!parsed.embeds[0].fields[1].inline);
    let back = serde_json::to_value(&parsed).unwrap();
    // Written back exactly as sent: `inline` only when true.
    assert_eq!(back["embeds"], body["embeds"]);
    assert!(back["embeds"][0]["fields"][1].get("inline").is_none());
    assert_eq!(back["embeds"][0]["author"], embed["author"]);
    assert_eq!(back["embeds"][0]["url"], embed["url"]);
}

#[test]
fn a_message_without_embeds_keeps_its_old_shape() {
    let send = message::Send {
        components: Vec::new(),
        sticker_ids: Vec::new(),
        flags: None,
        content: "hi".into(),
        embeds: Vec::new(),
        reply_to: None,
        mentions: None,
        attachments: Vec::new(),
        sealed: None,
    };
    assert_eq!(
        serde_json::to_value(&send).unwrap(),
        json!({"content": "hi"})
    );
    // Old messages and old peers: no `embeds` field parses as none.
    let old = json!({
        "message_id": MSG, "channel_id": MSG, "sequence": 1, "author_id": MSG,
        "created_at": 5, "content": "hi",
        "mentions": {"everyone": false, "members": [], "roles": []},
        "attachments": [], "reactions": [],
    });
    let m: Message = serde_json::from_value(old.clone()).unwrap();
    assert!(m.embeds.is_empty());
    assert_eq!(serde_json::to_value(&m).unwrap(), old);
}

#[test]
fn an_edit_tells_unchanged_from_removed() {
    let Command::MessageEdit(keep) =
        parse("message.edit", &json!({"message_id": MSG, "content": "x"})).unwrap()
    else {
        panic!("not a message.edit");
    };
    assert_eq!(keep.embeds, None);
    let Command::MessageEdit(clear) = parse("message.edit", &edit(json!([]))).unwrap() else {
        panic!("not a message.edit");
    };
    assert_eq!(clear.embeds, Some(Vec::new()));
    // `[]` survives serialisation, in the command and in `message.updated`.
    assert_eq!(serde_json::to_value(&clear).unwrap()["embeds"], json!([]));
    let updated = MessageUpdated {
        message_id: clear.message_id,
        content: String::new(),
        embeds: Some(Vec::new()),
        components: None,
        flags: None,
        mentions: None,
        edited_at: 9,
        sealed: None,
    };
    let v = serde_json::to_value(&updated).unwrap();
    assert_eq!(v["embeds"], json!([]));
    let unchanged = MessageUpdated {
        embeds: None,
        ..updated
    };
    assert!(
        serde_json::to_value(&unchanged)
            .unwrap()
            .get("embeds")
            .is_none()
    );
}

#[test]
fn content_may_be_empty_only_beside_an_attachment_or_an_embed() {
    bad("message.send", &json!({"content": ""}), "content");
    bad(
        "message.send",
        &json!({"content": "", "embeds": []}),
        "content",
    );
    ok("message.send", &send(json!([{"title": "t"}])));
    ok(
        "message.send",
        &json!({"content": "", "attachments": [id(1)]}),
    );
    // An edit's empty content is checked against the stored message by the host.
    ok("message.edit", &json!({"message_id": MSG, "content": ""}));
    too_large(
        "message.send",
        &json!({"content": "x".repeat(4_001), "embeds": [{"title": "t"}]}),
        "content",
        4_000,
    );
}

#[test]
fn every_text_has_its_limit() {
    let cases: [(Value, &str, u64); 6] = [
        (json!({"title": "x".repeat(257)}), "embeds.title", 256),
        (
            json!({"description": "x".repeat(4_097)}),
            "embeds.description",
            4_096,
        ),
        (
            json!({"author": {"name": "x".repeat(257)}}),
            "embeds.author.name",
            256,
        ),
        (
            json!({"footer": {"text": "x".repeat(2_049)}}),
            "embeds.footer.text",
            2_048,
        ),
        (
            json!({"fields": [{"name": "x".repeat(257), "value": "v"}]}),
            "embeds.fields.name",
            256,
        ),
        (
            json!({"fields": [{"name": "n", "value": "x".repeat(1_025)}]}),
            "embeds.fields.value",
            1_024,
        ),
    ];
    for (embed, field, limit) in cases {
        both(&json!([embed]), |n, b| too_large(n, b, field, limit));
    }
    let at_limits = json!([{
        "title": "é".repeat(256),
        "description": "x".repeat(4_096),
        "author": {"name": "x".repeat(256)},
        "footer": {"text": "x".repeat(1_000)},
    }]);
    // 256 + 4 096 + 256 + 1 000 = 5 608 ≤ 6 000.
    both(&at_limits, ok);
    // Present texts may not be empty.
    for (embed, field) in [
        (json!({"title": ""}), "embeds.title"),
        (
            json!({"title": "t", "description": ""}),
            "embeds.description",
        ),
        (json!({"author": {"name": ""}}), "embeds.author.name"),
        (json!({"footer": {"text": ""}}), "embeds.footer.text"),
        (
            json!({"fields": [{"name": "", "value": "v"}]}),
            "embeds.fields.name",
        ),
        (
            json!({"fields": [{"name": "n", "value": ""}]}),
            "embeds.fields.value",
        ),
    ] {
        both(&json!([embed]), |n, b| bad(n, b, field));
    }
}

#[test]
fn counts_and_the_total_text_are_limited() {
    let ten: Vec<Value> = (0..10).map(|i| json!({"title": format!("{i}")})).collect();
    both(&json!(ten), ok);
    let eleven: Vec<Value> = (0..11).map(|i| json!({"title": format!("{i}")})).collect();
    both(&json!(eleven), |n, b| too_large(n, b, "embeds", 10));

    let field = json!({"name": "n", "value": "v"});
    both(&json!([{"fields": vec![field.clone(); 25]}]), ok);
    both(&json!([{"fields": vec![field; 26]}]), |n, b| {
        too_large(n, b, "embeds.fields", 25);
    });

    // Two embeds of 3 000 scalars each are exactly 6 000; one more scalar is over.
    let half = json!({"description": "x".repeat(2_744), "title": "y".repeat(256)});
    both(&json!([half, half]), ok);
    let over = json!({"description": "x".repeat(2_745), "title": "y".repeat(256)});
    both(&json!([half, over]), |n, b| {
        too_large(n, b, "embeds", 6_000)
    });
    // Field names and values, author names and footer texts count too.
    let fields: Vec<Value> = (0..6)
        .map(|_| json!({"name": "n".repeat(10), "value": "v".repeat(990)}))
        .collect();
    let counted = json!([{"fields": fields, "author": {"name": "a"}}]);
    both(&counted, |n, b| too_large(n, b, "embeds", 6_000));
}

#[test]
fn an_embed_must_show_something() {
    for embed in [
        json!({}),
        json!({"color": 5}),
        json!({"timestamp": 5, "color": 5}),
        json!({"fields": []}),
    ] {
        both(&json!([embed]), |n, b| bad(n, b, "embeds"));
    }
    both(&json!([{"title": "t", "color": 0x0100_0000}]), |n, b| {
        bad(n, b, "embeds.color");
    });
    both(
        &json!([{"title": "t", "timestamp": 1_u64 << 53}]),
        |n, b| {
            bad(n, b, "embeds.timestamp");
        },
    );
}

#[test]
fn links_are_https_only() {
    for url in [
        "https://example.org",
        "HTTPS://example.org/a",
        "https://例え.jp/パス",
        "https://example.org:8443/a?b=c#d",
        "https://example.org/@someone",
        "https://example.org/a?to=me@example.org#x@y",
    ] {
        both(&json!([{"title": "t", "url": url}]), ok);
        both(&json!([{"author": {"name": "a", "url": url}}]), ok);
    }
    for url in [
        "http://example.org",
        "javascript:alert(1)",
        "data:text/html,hi",
        "ftp://example.org",
        "//example.org",
        "example.org",
        "https://",
        "https:///path",
        "https://exa mple.org",
        "https://example.org/\n",
        "https://example.org/\u{7f}",
        "https://example.org/\u{00a0}",
        "https://example.org/\u{202e}gro.elpmaxe",
        " https://example.org",
        "https://user@example.org",
        "https://user:pass@example.org/a",
        "https://trusted.example@evil.example",
        "https://:@example.org",
        "https://a@b@example.org?x",
        "https://user@example.org\\@trusted.example/",
    ] {
        both(&json!([{"title": "t", "url": url}]), |n, b| {
            bad(n, b, "embeds.url");
        });
        both(&json!([{"author": {"name": "a", "url": url}}]), |n, b| {
            bad(n, b, "embeds.author.url");
        });
    }
    let long = format!("https://example.org/{}", "a".repeat(2_048 - 20));
    assert_eq!(long.len(), 2_048);
    both(&json!([{"title": "t", "url": long}]), ok);
    let longer = format!("{long}a");
    both(&json!([{"title": "t", "url": longer}]), |n, b| {
        too_large(n, b, "embeds.url", 2_048);
    });
    // A link belongs to a title.
    both(
        &json!([{"description": "d", "url": "https://example.org"}]),
        |n, b| {
            bad(n, b, "embeds.url");
        },
    );
}

#[test]
fn pictures_are_attachments_of_the_same_message() {
    let (a, b) = (id(1), id(2));
    for (embed, field) in [
        (json!({"image": b}), "embeds.image"),
        (json!({"thumbnail": b}), "embeds.thumbnail"),
        (
            json!({"author": {"name": "n", "icon": b}}),
            "embeds.author.icon",
        ),
        (
            json!({"footer": {"text": "t", "icon": b}}),
            "embeds.footer.icon",
        ),
    ] {
        // Not listed in `attachments`: refused, so no picture is ever fetched from elsewhere.
        bad(
            "message.send",
            &json!({"content": "", "embeds": [embed], "attachments": [a]}),
            field,
        );
        bad(
            "message.send",
            &json!({"content": "", "embeds": [embed]}),
            field,
        );
        ok(
            "message.send",
            &json!({"content": "", "embeds": [embed], "attachments": [a, b]}),
        );
        // An edit cannot see the message's attachments; the host checks them.
        ok("message.edit", &edit(json!([embed])));
    }
    // A picture is an attachment id, never a URL.
    let url = json!({"image": "https://example.org/cat.png"});
    both(&json!([url]), |n, body| {
        assert!(matches!(
            parse(n, body),
            Err(BodyError::BadRequest { field: Some(f), .. }) if f == "embeds"
        ));
    });
    let embed: Embed =
        serde_json::from_value(json!({"image": a, "footer": {"text": "t", "icon": b}})).unwrap();
    let shown: Vec<&str> = embed.attachments().map(|(f, _)| f).collect();
    assert_eq!(shown, ["embeds.image", "embeds.footer.icon"]);
}
