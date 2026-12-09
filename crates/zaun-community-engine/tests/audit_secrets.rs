//! Audit `changes` never hold message content or secrets (specification §8.6, §8.8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::audit_db as db;
use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, community, ok};

fn audit(net: &mut Net, by: &mut Client, body: Value) -> Value {
    by.call(net, "audit.list", None, body)
}

#[test]
fn changes_never_hold_message_content_or_secrets() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Secrets", 1);
    let (g, c) = (f.general, f.genesis.community_id);
    let created = ok(&f.owner.call(
        &mut net,
        "invite.create",
        None,
        json!({ "max_uses": 3, "expires_in_s": 60 }),
    ));
    let link = created["link"].as_str().unwrap().to_owned();
    let secret = support::secret_of(&link);
    let content = "the-launch-code-is-0451";
    let sent = ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(g),
        json!({ "content": content }),
    ));
    let del = json!({ "message_id": sent["message_id"], "reason": "spam" });
    ok(&f.owner.call(&mut net, "message.delete", Some(g), del));
    // A handler that stored forbidden fields by mistake still leaks nothing.
    let raw = json!({ "content": [null, content], "invite_secret": [null, secret], "link": [null, link],
        "name": ["a", "b"] });
    db::raw_audit(
        &net.path,
        c,
        f.owner.member.unwrap(),
        &raw.to_string(),
        net.clock_now(),
    );

    let page = ok(&audit(&mut net, &mut f.owner, json!({ "limit": 100 })));
    let text = page.to_string();
    for leak in [content, secret.as_str(), link.as_str(), "zaun://join/"] {
        assert!(!text.contains(leak), "{leak} leaked: {text}");
    }
    assert_eq!(
        page["entries"][0]["changes"],
        json!([{ "field": "name", "old": "a", "new": "b" }])
    );
    assert_eq!(page["entries"][0]["target"], json!({ "t": "community" }));
    let deleted = &page["entries"][1];
    assert_eq!(deleted["action"], "message.delete");
    assert_eq!(deleted["reason"], "spam");
    assert_eq!(
        deleted["target"],
        json!({ "t": "message", "c": sent["message_id"] })
    );
    assert_eq!(page["entries"][2]["action"], "invite.create");
    assert_eq!(page["entries"][2]["target"]["c"], created["invite_id"]);
}
