//! `channel.update`: fields, history, parents and category sync (§8.2, permissions §2.4).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;
use zaun_community_protocol::ids::ChannelId;

#[test]
fn update_changes_fields_and_tells_viewers() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Edit", 1);
    let c = f.genesis.community_id;
    let ch = f.general;
    let denied = f.members[0].call(&mut net, "channel.update", Some(ch), json!({ "name": "x" }));
    assert_eq!(code(&denied), "FORBIDDEN");
    let missing = f.owner.call(
        &mut net,
        "channel.update",
        Some(ChannelId::random().unwrap()),
        json!({ "name": "x" }),
    );
    assert_eq!(code(&missing), "NOT_FOUND");

    let resp = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "name": "lobby", "topic": "hi", "slowmode_s": 7, "history": { "t": "last_n", "c": 5 } }),
    ));
    assert_eq!(resp["name"], "lobby");
    assert_eq!(resp["topic"], "hi");
    assert_eq!(resp["slowmode_s"], 7);
    assert_eq!(resp["history"], json!({ "t": "last_n", "c": 5 }));
    assert_eq!(resp["history_rev"], 2);
    let cleared = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "topic": null }),
    ));
    assert_eq!(cleared["topic"], json!(null));
    f.members[0].pull(&mut net);
    let updates = about(&f.members[0], "channel.updated", ch);
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["body"]["name"], "lobby");
    let rows: i64 = raw(&net)
        .query_row(
            "SELECT count(*) FROM channel_history_policies WHERE channel_id = ?1",
            [ch.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 2);
    assert!(audit_actions(&net, c).contains(&"channel.update".to_owned()));
    // Messages still go through under the new policy revision.
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "hi" }),
    ));
}

#[test]
fn moving_into_a_category_and_syncing_follow_the_rules() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Move", 1);
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "category" }, "name": "private", "overrides": deny_view_everyone() }),
    );
    let ch = f.general;
    let bad = f.owner.call(
        &mut net,
        "channel.update",
        Some(cat),
        json!({ "parent_id": ch }),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    let bad = f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "sync_with_parent": true }),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");

    // Moving keeps the channel's own overrides: nobody loses access by the move.
    let moved = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "parent_id": cat }),
    ));
    assert_eq!(moved["parent_id"], json!(cat));
    assert_eq!(moved["sync_with_parent"], false);
    f.members[0].pull(&mut net);
    assert!(about(&f.members[0], "channel.deleted", ch).is_empty());

    // Syncing adopts the category's overrides: the member loses access.
    let synced = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "sync_with_parent": true }),
    ));
    assert_eq!(synced["sync_with_parent"], true);
    f.members[0].pull(&mut net);
    let lost = about(&f.members[0], "channel.deleted", ch);
    assert_eq!(lost.len(), 1);
    assert_eq!(lost[0]["body"]["reason"], "access_lost");
    let hidden = f.members[0].call(&mut net, "channel.update", Some(ch), json!({ "name": "x" }));
    assert_eq!(code(&hidden), "NOT_FOUND");

    // Back to the top level: the copied overrides keep it hidden.
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({ "parent_id": null }),
    ));
    let still = f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "x" }),
    );
    assert_eq!(code(&still), "NOT_FOUND");
    f.members[0].pull(&mut net);
    assert!(about(&f.members[0], "channel.created", ch).is_empty());
}
