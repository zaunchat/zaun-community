//! F2 (permissions §4.2, §4.7): granting a role also grants its channel overrides, so the
//! granter must hold, in each channel, every bit the role's override there allows or denies.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::{channel, role as over};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RoleId;

fn new_role(net: &mut Net, by: &mut Client, name: &str, bits: P) -> Value {
    let body = json!({ "name": name, "permissions": bits.bits().to_string() });
    ok(&by.call(net, "role.create", None, body))["role_id"].clone()
}

fn assign(net: &mut Net, by: &mut Client, member: &Client, role: &Value) -> Value {
    let body = json!({ "member_id": member.member, "add": [role], "remove": [] });
    by.call(net, "member.roles.update", None, body)
}

/// A moderator with `MANAGE_ROLES` and a lower role `opener` whose override opens a private
/// channel the moderator cannot see; `plain` is as low and has no override.
struct World {
    net: Net,
    owner: Client,
    moderator: Client,
    other: Client,
    opener: Value,
    plain: Value,
}

fn world() -> World {
    let mut net = Net::new();
    let mut f = community(&mut net, "Grants", 2);
    let opener = new_role(&mut net, &mut f.owner, "opener", P::empty());
    let plain = new_role(&mut net, &mut f.owner, "plain", P::empty());
    let rules = P::MANAGE_ROLES | P::CREATE_INVITE;
    let manager = new_role(&mut net, &mut f.owner, "manager", rules);
    let opener_id: RoleId = serde_json::from_value(opener.clone()).unwrap();
    let overrides = json!([
        over(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL),
        over(opener_id, P::VIEW_CHANNEL | P::SEND_MESSAGES, P::empty()),
    ]);
    let body = json!({ "name": "secret", "kind": { "t": "text" }, "overrides": overrides });
    channel(&mut net, &mut f.owner, body);
    let other = f.members.pop().unwrap();
    let moderator = f.members.pop().unwrap();
    ok(&assign(&mut net, &mut f.owner, &moderator, &manager));
    World {
        net,
        owner: f.owner,
        moderator,
        other,
        opener,
        plain,
    }
}

#[test]
fn a_moderator_cannot_assign_itself_a_lower_role_opening_a_channel_it_cannot_see() {
    let mut w = world();
    let me = w.moderator.member;
    let mut m = w.moderator;
    let body = json!({ "member_id": me, "add": [w.opener], "remove": [] });
    let denied = m.call(&mut w.net, "member.roles.update", None, body);
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(denied["error"]["reason"], "hierarchy");
    let denied = assign(&mut w.net, &mut m, &w.other, &w.opener);
    assert_eq!(code(&denied), "FORBIDDEN", "nor anyone else");
    // The same role without the override is assignable; the owner may assign either.
    let body = json!({ "member_id": me, "add": [w.plain], "remove": [] });
    ok(&m.call(&mut w.net, "member.roles.update", None, body));
    ok(&assign(&mut w.net, &mut w.owner, &w.other, &w.opener));
}

#[test]
fn invitation_default_roles_check_the_role_overrides() {
    let mut w = world();
    let body = json!({ "max_uses": 0, "expires_in_s": null, "default_role_ids": [w.opener] });
    let denied = w.moderator.call(&mut w.net, "invite.create", None, body);
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(denied["error"]["reason"], "hierarchy");
    let body = json!({ "max_uses": 0, "expires_in_s": null, "default_role_ids": [w.plain] });
    ok(&w.moderator.call(&mut w.net, "invite.create", None, body));
}
