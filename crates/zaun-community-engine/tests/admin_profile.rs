//! `community.update` and the host-managed profile (specification §8.1, permissions §5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::ChannelId;

#[test]
fn community_update_needs_manage_community_and_notifies() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Update", 2);
    let c = f.genesis.community_id;
    let denied = f.members[0].call(
        &mut net,
        "community.update",
        None,
        json!({ "default_slowmode_s": 5 }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(
        denied["error"]["missing"],
        Permissions::MANAGE_COMMUNITY.bits().to_string()
    );

    seed_role(
        &net,
        c,
        Some(member_of(&f.members[0])),
        Permissions::MANAGE_COMMUNITY,
        1,
    );
    let resp = ok(&f.members[0].call(
        &mut net,
        "community.update",
        None,
        json!({ "default_slowmode_s": 30, "system_channel_id": null }),
    ));
    assert_eq!(resp["profile"]["default_slowmode_s"], 30);
    assert_eq!(resp["profile"]["system_channel_id"], json!(null));
    f.members[1].pull(&mut net);
    let seen = f.members[1].events_of("community.updated");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["body"]["default_slowmode_s"], 30);
    let got = ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    assert_eq!(got["profile"]["default_slowmode_s"], 30);
    assert!(audit_actions(&net, c).contains(&"community.update".to_owned()));
}

#[test]
fn system_channel_must_be_a_visible_non_category() {
    let mut net = Net::new();
    let mut f = community(&mut net, "System", 0);
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "category" }, "name": "cat" }),
    );
    let bad = f.owner.call(
        &mut net,
        "community.update",
        None,
        json!({ "system_channel_id": cat }),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    let missing = f.owner.call(
        &mut net,
        "community.update",
        None,
        json!({ "system_channel_id": ChannelId::random().unwrap() }),
    );
    assert_eq!(code(&missing), "NOT_FOUND");
    let set = ok(&f.owner.call(
        &mut net,
        "community.update",
        None,
        json!({ "system_channel_id": f.general }),
    ));
    assert_eq!(set["profile"]["system_channel_id"], json!(f.general));
    // Deleting the system channel clears it.
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(f.general), json!({})));
    let got = ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    assert_eq!(got["profile"]["system_channel_id"], json!(null));
}
