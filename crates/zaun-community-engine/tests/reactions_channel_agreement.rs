//! §7.1: a body `channel_id` and the envelope's must agree when both are present.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::ids::ChannelId;

#[test]
fn body_and_envelope_channel_ids_must_agree() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Agree", 0);
    let g = f.general;
    let made = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "x" }),
    ));
    let other: ChannelId = serde_json::from_value(made["channel_id"].clone()).unwrap();
    let body = json!({ "channel_id": other, "max_uses": 0, "expires_in_s": null });
    let resp = f.owner.call(&mut net, "invite.create", Some(g), body);
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "channel_id");
    let resp = f.owner.call(
        &mut net,
        "channel.delete",
        Some(g),
        json!({ "channel_id": other }),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "channel_id");
    let events = json!({ "stream": "channel", "channel_id": other, "after": 0, "limit": 10 });
    let resp = f.owner.call(&mut net, "sync.events", Some(g), events);
    assert_eq!(resp["error"]["field"], "channel_id");
    // Equal, or only one of the two: accepted as before.
    let same = json!({ "channel_id": g, "max_uses": 0, "expires_in_s": null });
    ok(&f.owner.call(&mut net, "invite.create", Some(g), same));
    let body_only = json!({ "channel_id": g, "max_uses": 0, "expires_in_s": null });
    ok(&f.owner.call(&mut net, "invite.create", None, body_only));
    ok(&f.owner.call(
        &mut net,
        "invite.create",
        Some(g),
        json!({ "max_uses": 0, "expires_in_s": null }),
    ));
}
