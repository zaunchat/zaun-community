//! What a bot without `message_content` gets (specification §8.13): an `automod.alert` with
//! `matched` emptied, and attachments only of messages that concern it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::automod_kit;
use crate::bot_kit;
use crate::support;

use admin_common::channel;
use automod_kit::{alerts, keyword_rule, post};
use bot_kit::{Files, connect_bot, dev_policy, install, net, package, upload};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::ids::AttachmentId;

const READ: u64 = 1 | 1 << 16 | 1 << 17;

/// Installs bot `app` subscribed to every event, with capabilities `caps`, and connects it.
fn bot(net: &mut Net, files: &Files, f: &mut Fixture, app: &str, caps: Value) -> (Client, Value) {
    let mut m: Value =
        serde_json::from_slice(&bot_kit::manifest(app, "1.0.0", READ, caps)).unwrap();
    m["events"] = json!(["*"]);
    let pkg = package(app, "1.0.0", None, &serde_json::to_vec(&m).unwrap());
    let card = ok(&install(
        net,
        files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    (connect_bot(net, &card, c), card)
}

#[test]
fn an_automod_alert_reaches_a_bot_without_message_content_without_what_matched() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "Alerts", 1);
    let (mut blind, _) = bot(&mut net, &files, &mut f, "org.example.blind", json!({}));
    let caps = json!({ "message_content": true });
    let (mut reader, _) = bot(&mut net, &files, &mut f, "org.example.reader", caps);
    let log = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "log" }),
    );
    keyword_rule(
        &mut net,
        &mut f.owner,
        &["free nitro"],
        "No scams.",
        Some(log),
    );
    let ch = f.general;
    let resp = post(&mut net, &mut f.members[0], ch, "get FREE NITRO here");
    assert_eq!(code(&resp), "BLOCKED");

    let got = alerts(&mut net, &mut blind);
    assert_eq!(got.len(), 1, "{got:?}");
    let body = &got[0]["body"];
    assert_eq!(body["matched"], "");
    assert_eq!(body["rule_name"], "words");
    assert_eq!(body["member_id"], json!(f.members[0].member));
    assert_eq!(body["actions"], json!(["block", "alert"]));

    let whole = alerts(&mut net, &mut reader);
    assert_eq!(whole.len(), 1);
    assert_eq!(whole[0]["body"]["matched"], "FREE NITRO");
    // A person always reads it whole.
    assert_eq!(
        alerts(&mut net, &mut f.owner)[0]["body"]["matched"],
        "FREE NITRO"
    );
}

#[test]
fn a_bot_without_message_content_downloads_only_files_of_messages_that_concern_it() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "Files", 0);
    let ch = f.general;
    let (mut blind, card) = bot(&mut net, &files, &mut f, "org.example.blind", json!({}));
    let caps = json!({ "message_content": true });
    let (mut reader, _) = bot(&mut net, &files, &mut f, "org.example.reader", caps);
    let attach = |net: &mut Net, f: &mut Fixture, body: Value, bytes: &[u8]| -> AttachmentId {
        let id = upload(net, &files, &mut f.owner, ch, bytes);
        let mut body = body;
        body["attachments"] = json!([id]);
        ok(&f.owner.call(net, "message.send", Some(ch), body));
        id
    };
    let plain = attach(
        &mut net,
        &mut f,
        json!({ "content": "a file" }),
        b"plain bytes",
    );
    let mentions = json!({ "everyone": false, "members": [card["member_id"]], "roles": [] });
    let named = attach(
        &mut net,
        &mut f,
        json!({ "content": "for the bot", "mentions": mentions }),
        b"named bytes",
    );
    let download = |net: &mut Net, who: &mut Client, id: AttachmentId| {
        let resp = who.call(
            net,
            "attachment.download",
            Some(ch),
            json!({ "attachment_id": id }),
        );
        net.transport.controls.clear();
        resp
    };
    assert_eq!(code(&download(&mut net, &mut blind, plain)), "NOT_FOUND");
    let got = ok(&download(&mut net, &mut blind, named));
    assert_eq!(got["attachment_id"], json!(named));
    ok(&download(&mut net, &mut reader, plain));
    ok(&download(&mut net, &mut f.owner, plain));
}
