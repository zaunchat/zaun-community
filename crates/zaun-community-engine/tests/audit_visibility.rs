//! `audit.list` omits entries about channels the viewer cannot see (permissions §7).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::audit_db as db;
use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RoleId;

fn audit(net: &mut Net, by: &mut Client, body: Value) -> Value {
    by.call(net, "audit.list", None, body)
}

fn actions(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn entries_about_hidden_channels_are_omitted_before_paging() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 1);
    let c = f.genesis.community_id;
    let deny = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE }, "allow": "0",
        "deny": P::VIEW_CHANNEL.bits().to_string() }]);
    let body = json!({ "kind": { "t": "text" }, "name": "staff", "overrides": deny });
    ok(&f.owner.call(&mut net, "channel.create", None, body));
    db::grant(
        &net.path,
        c,
        f.members[0].member.unwrap(),
        P::VIEW_AUDIT_LOG,
        60,
    );

    let owner = ok(&audit(&mut net, &mut f.owner, json!({ "limit": 10 })));
    assert_eq!(actions(&owner), ["channel.create", "invite.create"]);
    let one = ok(&audit(&mut net, &mut f.members[0], json!({ "limit": 1 })));
    assert_eq!(actions(&one), ["invite.create"]);
    assert_eq!(one["has_more"], false, "hidden entries do not count");
    assert!(!one.to_string().contains("staff"));
}

#[test]
fn entries_about_deleted_channels_are_for_owner_and_administrators_only() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Gone", 2);
    let c = f.genesis.community_id;
    let made = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "old" }),
    ));
    let ch = serde_json::from_value(made["channel_id"].clone()).unwrap();
    db::drop_channel(&net.path, c, ch);
    db::grant(
        &net.path,
        c,
        f.members[0].member.unwrap(),
        P::VIEW_AUDIT_LOG,
        60,
    );
    db::grant(
        &net.path,
        c,
        f.members[1].member.unwrap(),
        P::ADMINISTRATOR,
        61,
    );
    let viewer = ok(&audit(&mut net, &mut f.members[0], json!({ "limit": 10 })));
    assert_eq!(actions(&viewer), ["invite.create"]);
    for who in [&mut f.owner, &mut f.members[1]] {
        let page = ok(&audit(&mut net, who, json!({ "limit": 10 })));
        assert_eq!(actions(&page), ["channel.create", "invite.create"]);
    }
}
