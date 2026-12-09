//! H3 (permissions §4.1, §4.2): a member grants only bits it holds, unless it is the owner or
//! holds `ADMINISTRATOR`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn role(net: &mut Net, by: &mut Client, name: &str, bits: P) -> Value {
    let body = json!({ "name": name, "permissions": bits.bits().to_string() });
    by.call(net, "role.create", None, body)
}

fn assign(net: &mut Net, by: &mut Client, member: &Client, role: &Value) -> Value {
    let body = json!({ "member_id": member.member, "add": [role], "remove": [] });
    by.call(net, "member.roles.update", None, body)
}

fn bits(n: P) -> String {
    n.bits().to_string()
}

#[test]
fn only_held_bits_can_be_granted_unless_admin_or_owner() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Grants", 2);
    let kicker = ok(&role(&mut net, &mut f.owner, "kicker", P::KICK_MEMBERS))["role_id"].clone();
    let manager = ok(&role(&mut net, &mut f.owner, "manager", P::MANAGE_ROLES));
    assert_eq!(
        manager["position"], 2,
        "the owner's new role goes above every role"
    );
    let manager = manager["role_id"].clone();
    let (m0, rest) = f.members.split_first_mut().unwrap();
    ok(&assign(&mut net, &mut f.owner, m0, &manager));
    m0.pull(&mut net);
    let updated = m0.events_of("member.roles_updated");
    assert_eq!(
        updated.last().unwrap()["body"]["role_ids"],
        json!([manager])
    );

    let denied = role(&mut net, m0, "bans", P::BAN_MEMBERS);
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(denied["error"]["missing"], bits(P::BAN_MEMBERS));
    let denied = assign(&mut net, m0, &rest[0], &kicker);
    assert_eq!(
        code(&denied),
        "FORBIDDEN",
        "assigning a role with bits not held"
    );
    assert_eq!(denied["error"]["missing"], bits(P::KICK_MEMBERS));
    let denied = assign(&mut net, m0, &rest[0], &manager);
    assert_eq!(
        denied["error"]["reason"], "hierarchy",
        "not at or above one's top"
    );

    let plain = ok(&role(&mut net, m0, "plain", P::empty()));
    assert_eq!(plain["position"], 2, "directly below the actor's top role");
    let raise = json!({ "role_id": plain["role_id"], "permissions": bits(P::KICK_MEMBERS) });
    assert_eq!(
        code(&m0.call(&mut net, "role.update", None, raise)),
        "FORBIDDEN"
    );

    let admin =
        json!({ "role_id": manager, "permissions": bits(P::MANAGE_ROLES | P::ADMINISTRATOR) });
    ok(&f.owner.call(&mut net, "role.update", None, admin));
    ok(&assign(&mut net, m0, &rest[0], &kicker));
    let made = ok(&role(&mut net, m0, "bans", P::BAN_MEMBERS));
    assert_eq!(made["permissions"], bits(P::BAN_MEMBERS));
    let own_top = json!({
        "role_id": manager,
        "permissions": bits(P::MANAGE_ROLES),
    });
    let r = m0.call(&mut net, "role.update", None, own_top);
    assert_eq!(
        r["error"]["reason"], "hierarchy",
        "one's own top role is not below oneself"
    );
}

#[test]
fn everyone_role_accepts_only_permissions() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Everyone", 1);
    let everyone = "AAAAAAAAAAAAAAAAAAAAAA";
    let renamed = json!({ "role_id": everyone, "name": "all" });
    assert_eq!(
        code(&f.owner.call(&mut net, "role.update", None, renamed)),
        "BAD_REQUEST"
    );
    let roles = ok(&f
        .owner
        .call(&mut net, "sync.snapshot", None, json!({ "part": "roles" })));
    let old: u64 = roles["items"][0]["permissions"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let without_reactions = old & !P::ADD_REACTIONS.bits();
    let body = json!({ "role_id": everyone, "permissions": without_reactions.to_string() });
    let r = ok(&f.owner.call(&mut net, "role.update", None, body));
    assert_eq!(r["position"], 0);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(m.events_of("role.updated").len(), 1);
    let denied = m.call(
        &mut net,
        "role.update",
        None,
        json!({ "role_id": everyone, "permissions": "0" }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
}
