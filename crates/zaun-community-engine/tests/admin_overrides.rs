//! `channel.permissions.update`: validation, hierarchy and category sync (§8.2; permissions
//! §2.2, §2.4, §4.4).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::{Value, json};
use support::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RoleId;

#[test]
fn overrides_are_validated() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Valid", 1);
    let ch = f.general;
    let both = set(json!([role(
        RoleId::EVERYONE,
        P::SEND_MESSAGES,
        P::SEND_MESSAGES
    )]));
    let resp = f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), both);
    assert_eq!(code(&resp), "BAD_REQUEST");
    let admin = set(json!([role(
        RoleId::EVERYONE,
        P::ADMINISTRATOR,
        P::empty()
    )]));
    let resp = f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), admin);
    assert_eq!(code(&resp), "BAD_REQUEST");
    let ghost = set(json!([role(
        RoleId::random().unwrap(),
        P::SEND_MESSAGES,
        P::empty()
    )]));
    let resp = f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), ghost);
    assert_eq!(code(&resp), "NOT_FOUND");
    let plain = set(json!([role(
        RoleId::EVERYONE,
        P::empty(),
        P::SEND_MESSAGES
    )]));
    let resp = f.members[0].call(&mut net, "channel.permissions.update", Some(ch), plain);
    assert_eq!(code(&resp), "FORBIDDEN");
    assert_eq!(resp["error"]["missing"], bits(P::MANAGE_ROLES));
}

#[test]
fn a_non_owner_cannot_edit_beyond_its_bits_or_rank() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Rank", 2);
    let c = f.genesis.community_id;
    let ch = f.general;
    let (m0, m1) = (member_of(&f.members[0]), member_of(&f.members[1]));
    // A role-less member granted MANAGE_ROLES in the channel only.
    let grant = P::VIEW_CHANNEL | P::MANAGE_ROLES;
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        set(json!([member(m0, grant, P::empty())])),
    ));
    let mut try_set = |net: &mut Net, list: Value| {
        f.members[0].call(net, "channel.permissions.update", Some(ch), set(list))
    };
    let everyone = try_set(
        &mut net,
        json!([role(RoleId::EVERYONE, P::empty(), P::SEND_MESSAGES)]),
    );
    assert_eq!(code(&everyone), "FORBIDDEN");
    assert_eq!(everyone["error"]["reason"], "hierarchy");
    let peer = try_set(&mut net, json!([member(m1, P::empty(), P::SEND_MESSAGES)]));
    assert_eq!(peer["error"]["reason"], "hierarchy");
    let escalate = try_set(
        &mut net,
        json!([member(m0, grant | P::MANAGE_MESSAGES, P::empty())]),
    );
    assert_eq!(code(&escalate), "FORBIDDEN");
    assert_eq!(escalate["error"]["missing"], bits(P::MANAGE_MESSAGES));
    ok(&try_set(
        &mut net,
        json!([member(m0, grant | P::SEND_MESSAGES, P::empty())]),
    ));

    // With a role at position 1: lower targets pass, a higher role does not.
    seed_role(&net, c, Some(m0), P::empty(), 1);
    let high = seed_role(&net, c, None, P::empty(), 2);
    ok(&try_set(
        &mut net,
        json!([member(m1, P::empty(), P::SEND_MESSAGES)]),
    ));
    ok(&try_set(
        &mut net,
        json!([role(RoleId::EVERYONE, P::empty(), P::ADD_REACTIONS)]),
    ));
    let above = try_set(&mut net, json!([role(high, P::empty(), P::SEND_MESSAGES)]));
    assert_eq!(above["error"]["reason"], "hierarchy");
    // Bits the actor lacks cannot be denied either.
    let deny = try_set(
        &mut net,
        json!([member(m1, P::empty(), P::MANAGE_MESSAGES)]),
    );
    assert_eq!(deny["error"]["missing"], bits(P::MANAGE_MESSAGES));
    assert!(audit_actions(&net, c).contains(&"channel.permissions_update".to_owned()));
}

#[test]
fn editing_a_synced_channel_copies_the_category_and_unsyncs() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Sync", 1);
    let m0 = member_of(&f.members[0]);
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "category" }, "name": "cat" }),
    );
    let child = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "child", "parent_id": cat }),
    );
    let other = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "text" }, "name": "other", "parent_id": cat }),
    );
    // Editing the category reaches the synced children: the member loses all three.
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(cat),
        set(json!([role(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL)])),
    ));
    f.members[0].pull(&mut net);
    for ch in [cat, child, other] {
        assert_eq!(about(&f.members[0], "channel.deleted", ch).len(), 1);
    }
    // Editing a synced child: the category's override is copied, the edit applied on top.
    let resp = ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(child),
        set(json!([member(m0, P::VIEW_CHANNEL, P::empty())])),
    ));
    assert_eq!(resp["sync_with_parent"], false);
    assert_eq!(resp["overrides"].as_array().unwrap().len(), 2);
    f.members[0].pull(&mut net);
    assert_eq!(gained(&f.members[0], child), 1);
    assert!(gained(&f.members[0], other) == 0);
    // The category no longer drives the unsynced child.
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(cat),
        json!({ "set": [], "remove": [{ "t": "role", "c": RoleId::EVERYONE }] }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(gained(&f.members[0], other), 1);
    assert_eq!(gained(&f.members[0], child), 1);
}

#[test]
fn creating_a_channel_with_overrides_needs_manage_roles_there() {
    let mut net = Net::new();
    let mut f = community(&mut net, "CreateOverrides", 1);
    let c = f.genesis.community_id;
    let m0 = member_of(&f.members[0]);
    let channels = seed_role(&net, c, Some(m0), P::MANAGE_CHANNELS, 1);
    let deny_send = json!([role(RoleId::EVERYONE, P::empty(), P::SEND_MESSAGES)]);
    let text = |overrides: Option<Value>| {
        let mut b = json!({ "kind": { "t": "text" }, "name": "t" });
        if let Some(o) = overrides {
            b["overrides"] = o;
        }
        b
    };
    let refused = f.members[0].call(
        &mut net,
        "channel.create",
        None,
        text(Some(deny_send.clone())),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(refused["error"]["missing"], bits(P::MANAGE_ROLES));
    // Dropping an announcement channel's default deny is an override decision too.
    let announce = json!({ "kind": { "t": "announcement" }, "name": "a", "overrides": [] });
    let dropped = f.members[0].call(&mut net, "channel.create", None, announce);
    assert_eq!(code(&dropped), "FORBIDDEN");
    ok(&f.members[0].call(&mut net, "channel.create", None, text(None)));
    // With MANAGE_ROLES, the bits are checked in the channel being created: a parent that
    // denies the actor a bit keeps it from granting that bit to others.
    raw(&net)
        .execute(
            "UPDATE roles SET permissions = ?3 WHERE community_id = ?1 AND role_id = ?2",
            rusqlite::params![
                c.as_bytes(),
                channels.as_bytes(),
                (P::MANAGE_CHANNELS | P::MANAGE_ROLES).bits() as i64
            ],
        )
        .unwrap();
    ok(&f.members[0].call(
        &mut net,
        "channel.create",
        None,
        text(Some(deny_send.clone())),
    ));
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({ "kind": { "t": "category" }, "name": "cat",
                "overrides": [member(m0, P::empty(), P::ATTACH_FILES)] }),
    );
    let grant = json!({ "kind": { "t": "text" }, "name": "child", "parent_id": cat,
        "overrides": [role(RoleId::EVERYONE, P::ATTACH_FILES, P::empty())] });
    let beyond = f.members[0].call(&mut net, "channel.create", None, grant);
    assert_eq!(code(&beyond), "FORBIDDEN");
}

#[test]
fn stored_unknown_bits_pass_through_and_new_ones_are_refused() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Unknown", 1);
    let c = f.genesis.community_id;
    let ch = f.general;
    let m0 = member_of(&f.members[0]);
    let future = P::from_bits_retain(1 << 60);
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        set(json!([role(
            RoleId::EVERYONE,
            P::empty(),
            P::SEND_MESSAGES
        )])),
    ));
    // A newer peer stored an unknown bit (permissions §1.2).
    raw(&net)
        .execute(
            "UPDATE permission_overwrites SET deny = deny | (1 << 60) \
             WHERE community_id = ?1 AND channel_id = ?2",
            rusqlite::params![c.as_bytes(), ch.as_bytes()],
        )
        .unwrap();
    // Sent back unchanged, it passes through (§2.2).
    let kept = ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        set(json!([role(
            RoleId::EVERYONE,
            P::empty(),
            P::SEND_MESSAGES | P::ADD_REACTIONS | future
        )])),
    ));
    let everyone = kept["overrides"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["target"]["t"] == "role")
        .unwrap()
        .clone();
    assert_eq!(
        everyone["deny"],
        bits(P::SEND_MESSAGES | P::ADD_REACTIONS | future)
    );
    // Newly set on another target, it is refused.
    let fresh = f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(ch),
        set(json!([member(m0, P::empty(), future)])),
    );
    assert_eq!(code(&fresh), "BAD_REQUEST");
}
