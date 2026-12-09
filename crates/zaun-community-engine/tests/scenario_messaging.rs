//! Scenario 1: create, admit, post, push; announcement permissions.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};

#[test]
fn members_receive_pushed_messages_and_announcements_are_owner_only() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Rustaceans", 2);
    let general = f.general;
    let sent = ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "hello all" }),
    ));
    assert_eq!(sent["sequence"], 1);
    f.owner.pull(&mut net);
    f.members[1].pull(&mut net);
    for c in [&f.owner, &f.members[1]] {
        let got = c.events_of("message.created");
        assert_eq!(got.len(), 1, "{:?}", c.events);
        assert_eq!(got[0]["body"]["content"], "hello all");
        assert_eq!(got[0]["sequence"], 1);
        assert_eq!(got[0]["stream"], "channel");
        assert_eq!(got[0]["actor_id"], json!(f.members[0].member));
    }

    let ann = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "announcement" }, "name": "news" }),
    ));
    let ann_id = serde_json::from_value(ann["channel_id"].clone()).unwrap();
    let denied = f.members[0].call(
        &mut net,
        "message.send",
        Some(ann_id),
        json!({ "content": "may I?" }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(denied["error"]["missing"], "65536", "SEND_MESSAGES");
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ann_id),
        json!({ "content": "release day" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("channel.created").len(), 1);
    assert!(
        f.members[0]
            .events_of("message.created")
            .iter()
            .any(|e| e["body"]["content"] == "release day")
    );
}
