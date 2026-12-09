//! F2 beyond `member.roles.update` (permissions §4.2, §4.7): overrides on categories and
//! their synced children, invitation default roles dropped at redemption, and approval.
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

fn id(v: &Value) -> RoleId {
    serde_json::from_value(v.clone()).unwrap()
}

fn give(net: &mut Net, by: &mut Client, member: &Value, role: &Value) -> Value {
    let body = json!({ "member_id": member, "add": [role], "remove": [] });
    by.call(net, "member.roles.update", None, body)
}

/// A category with `overrides` and one synced text child.
fn category(net: &mut Net, owner: &mut Client, name: &str, overrides: Value) {
    let body = json!({ "kind": { "t": "category" }, "name": name, "overrides": overrides });
    let cat = channel(net, owner, body);
    let child =
        json!({ "kind": { "t": "text" }, "name": format!("{name}-chat"), "parent_id": cat });
    channel(net, owner, child);
}

#[test]
fn a_category_override_is_checked_in_the_category_and_its_synced_children() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cats", 1);
    let hidden = new_role(&mut net, &mut f.owner, "hidden", P::empty());
    let lounge = new_role(&mut net, &mut f.owner, "lounge", P::empty());
    let manager = new_role(&mut net, &mut f.owner, "manager", P::MANAGE_ROLES);
    let opens = P::VIEW_CHANNEL | P::SEND_MESSAGES;
    let staff = json!([
        over(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL),
        over(id(&hidden), opens, P::empty()),
    ]);
    category(&mut net, &mut f.owner, "staff", staff);
    // Everyone sees and writes in the lounge; its role override grants nothing new there.
    // `SEND_MESSAGES` does not apply to the category itself, only to its child (§1.3).
    category(
        &mut net,
        &mut f.owner,
        "lounge",
        json!([over(id(&lounge), opens, P::empty())]),
    );
    let mut m = f.members.pop().unwrap();
    let me = json!(m.member);
    ok(&give(&mut net, &mut f.owner, &me, &manager));
    let denied = give(&mut net, &mut m, &me, &hidden);
    assert_eq!(denied["error"]["reason"], "hierarchy");
    ok(&give(&mut net, &mut m, &me, &lounge));
}

#[test]
fn a_default_role_the_issuer_can_no_longer_grant_is_dropped_at_redemption() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Drop", 1);
    let plain = new_role(&mut net, &mut f.owner, "plain", P::empty());
    let manager = new_role(
        &mut net,
        &mut f.owner,
        "manager",
        P::MANAGE_ROLES | P::CREATE_INVITE,
    );
    let mut m = f.members.pop().unwrap();
    ok(&give(&mut net, &mut f.owner, &json!(m.member), &manager));
    let body = json!({ "max_uses": 0, "expires_in_s": null, "default_role_ids": [plain] });
    let link = ok(&m.call(&mut net, "invite.create", None, body));
    let secret = support::secret_of(link["link"].as_str().unwrap());
    // Later the role opens a channel the issuer cannot see.
    let overrides = json!([
        over(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL),
        over(id(&plain), P::VIEW_CHANNEL, P::empty()),
    ]);
    let body = json!({ "kind": { "t": "text" }, "name": "secret", "overrides": overrides });
    channel(&mut net, &mut f.owner, body);
    let mut newcomer = net.connect("newcomer");
    let joined = ok(&newcomer.redeem(&mut net, f.genesis.community_id, &secret, "new"));
    let get = json!({ "member_id": joined["member_id"] });
    let member = ok(&f.owner.call(&mut net, "member.get", None, get));
    assert_eq!(
        member["role_ids"],
        json!([]),
        "the role is dropped, not granted"
    );
}

#[test]
fn approval_checks_the_default_roles_overrides_against_the_approver() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Approve", 1);
    let opener = new_role(&mut net, &mut f.owner, "opener", P::empty());
    let approver = new_role(&mut net, &mut f.owner, "approver", P::APPROVE_MEMBERS);
    let overrides = json!([
        over(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL),
        over(id(&opener), P::VIEW_CHANNEL, P::empty()),
    ]);
    let body = json!({ "kind": { "t": "text" }, "name": "secret", "overrides": overrides });
    channel(&mut net, &mut f.owner, body);
    let mut m = f.members.pop().unwrap();
    ok(&give(&mut net, &mut f.owner, &json!(m.member), &approver));
    let body = json!({ "max_uses": 0, "expires_in_s": null, "requires_approval": true,
        "default_role_ids": [opener] });
    let link = ok(&f.owner.call(&mut net, "invite.create", None, body));
    let secret = support::secret_of(link["link"].as_str().unwrap());
    let mut newcomer = net.connect("newcomer");
    let joined = ok(&newcomer.redeem(&mut net, f.genesis.community_id, &secret, "new"));
    assert_eq!(joined["state"]["t"], "pending");
    let body = json!({ "member_id": joined["member_id"] });
    let denied = m.call(&mut net, "membership.approve", None, body.clone());
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(denied["error"]["reason"], "hierarchy");
    let approved = ok(&f.owner.call(&mut net, "membership.approve", None, body));
    assert_eq!(approved["role_ids"], json!([opener]));
}
