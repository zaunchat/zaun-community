//! `channel.delete` and `channel.reorder` (specification §8.2, §9.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;

#[test]
fn deleting_a_category_keeps_its_children_hidden() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Delete", 1);
    let c = f.genesis.community_id;
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "category" }, "name": "staff", "overrides": deny_view_everyone() }),
    );
    let child = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "staff-chat", "parent_id": cat }),
    );
    let denied = f.members[0].call(&mut net, "channel.delete", Some(f.general), json!({}));
    assert_eq!(code(&denied), "FORBIDDEN");
    let hidden = f.members[0].call(&mut net, "channel.delete", Some(cat), json!({}));
    assert_eq!(code(&hidden), "NOT_FOUND");

    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(cat), json!({})));
    f.owner.pull(&mut net);
    assert_eq!(about(&f.owner, "channel.deleted", cat).len(), 1);
    let moved = about(&f.owner, "channel.updated", child);
    assert_eq!(moved.last().unwrap()["body"]["parent_id"], json!(null));
    assert_eq!(moved.last().unwrap()["body"]["sync_with_parent"], false);
    f.members[0].pull(&mut net);
    assert!(about(&f.members[0], "channel.created", child).is_empty());
    let still = f.members[0].call(
        &mut net,
        "message.send",
        Some(child),
        json!({ "content": "x" }),
    );
    assert_eq!(code(&still), "NOT_FOUND");

    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "x" }),
    ));
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(f.general), json!({})));
    f.members[0].pull(&mut net);
    let gone = about(&f.members[0], "channel.deleted", f.general);
    assert_eq!(gone.len(), 1);
    assert!(gone[0]["body"].get("reason").is_none());
    let after = f.members[0].call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "y" }),
    );
    assert_eq!(code(&after), "NOT_FOUND");
    let actions = audit_actions(&net, c);
    assert_eq!(actions.iter().filter(|a| *a == "channel.delete").count(), 2);
}

#[test]
fn reorder_tells_each_member_only_what_it_sees() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Order", 1);
    let secret = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "secret", "overrides": deny_view_everyone() }),
    );
    let denied = f.members[0].call(
        &mut net,
        "channel.reorder",
        None,
        json!({ "positions": [{ "channel_id": f.general, "position": 3, "parent_id": null }] }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
    let hidden = f.members[0].call(
        &mut net,
        "channel.reorder",
        None,
        json!({ "positions": [{ "channel_id": secret, "position": 0, "parent_id": null }] }),
    );
    assert_eq!(code(&hidden), "NOT_FOUND");

    ok(&f.owner.call(
        &mut net,
        "channel.reorder",
        None,
        json!({ "positions": [
            { "channel_id": f.general, "position": 1, "parent_id": null },
            { "channel_id": secret, "position": 0, "parent_id": null },
        ] }),
    ));
    f.owner.pull(&mut net);
    f.members[0].pull(&mut net);
    let mine = f.members[0].events_of("channel.reordered");
    assert_eq!(mine.len(), 1);
    assert_eq!(
        mine[0]["body"]["positions"],
        json!([{ "channel_id": f.general, "position": 1, "parent_id": null }])
    );
    let owners = f.owner.events_of("channel.reordered");
    assert_eq!(owners.len(), 1);
    assert_eq!(owners[0]["body"]["positions"].as_array().unwrap().len(), 2);
    let snapshot = ok(&f.owner.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels", "limit": 10 }),
    ));
    let general = snapshot["items"]
        .as_array()
        .or(snapshot["channels"].as_array())
        .unwrap()
        .iter()
        .find(|c| c["channel_id"] == json!(f.general))
        .cloned()
        .unwrap();
    assert_eq!(general["position"], 1);
}
