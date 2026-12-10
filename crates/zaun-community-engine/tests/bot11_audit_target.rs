//! `audit.list`'s `target_id` (specification §8.8): only entries whose `target.c` is exactly
//! that text, combined with the other filters.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::ids::{ChannelId, MessageId};

fn send(net: &mut Net, by: &mut Client, ch: ChannelId, text: &str) -> MessageId {
    net.clock.advance(1_000);
    let sent = ok(&by.call(net, "message.send", Some(ch), json!({ "content": text })));
    serde_json::from_value(sent["message_id"].clone()).unwrap()
}

fn audit(net: &mut Net, by: &mut Client, body: Value) -> Value {
    by.call(net, "audit.list", None, body)
}

#[test]
fn target_id_keeps_the_entries_about_one_object() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Target", 1);
    let ch = f.general;
    let a = send(&mut net, &mut f.owner, ch, "a");
    let b = send(&mut net, &mut f.owner, ch, "b");
    for (verb, m) in [("pin", a), ("pin", b), ("unpin", a)] {
        ok(&f.owner.call(
            &mut net,
            &format!("message.{verb}"),
            Some(ch),
            json!({ "message_id": m }),
        ));
    }
    let member = f.members[0].member.unwrap();
    let until = json!({ "member_id": member, "until": net.clock_now() + 60_000 });
    ok(&f.owner.call(&mut net, "member.timeout", None, until));
    let about_a = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 10, "target_id": a }),
    ));
    let actions: Vec<&str> = about_a["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["message.unpin", "message.pin"]);
    assert!(
        about_a["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["target"]["c"] == json!(a))
    );
    // With another filter, and paged.
    let one = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 1, "target_id": a, "action": "message.pin" }),
    ));
    assert_eq!(one["entries"].as_array().unwrap().len(), 1);
    assert_eq!(one["has_more"], false);
    let first = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 1, "target_id": a }),
    ));
    assert_eq!(first["has_more"], true);
    // A member target.
    let timed = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 10, "target_id": member }),
    ));
    assert_eq!(timed["entries"][0]["action"], "member.timeout");
    assert_eq!(timed["entries"].as_array().unwrap().len(), 1);
    // Text that names nothing, or is not base64url: an empty page.
    for none in ["AAAAAAAAAAAAAAAAAAAAAA", "not base64!"] {
        let page = ok(&audit(
            &mut net,
            &mut f.owner,
            json!({ "limit": 10, "target_id": none }),
        ));
        assert_eq!(page, json!({ "entries": [], "has_more": false }));
    }
    let long = audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 10, "target_id": "a".repeat(65) }),
    );
    assert_eq!(code(&long), "PAYLOAD_TOO_LARGE");
}
