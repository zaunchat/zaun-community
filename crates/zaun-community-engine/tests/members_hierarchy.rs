//! Member management hierarchy (permissions §4.1, §4.3): nobody but the owner acts on the
//! owner, and acting on another member needs a strictly higher top position.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use proptest::prelude::*;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::MemberId;
use zaun_community_protocol::permissions::members::{kick_or_ban, nickname};
use zaun_community_protocol::permissions::{Party, Top, act_on};

fn party(id: u8, is_owner: bool, is_admin: bool, top: u32) -> Party {
    Party {
        id: MemberId::from_slice(&[id; 16]).unwrap(),
        is_owner,
        is_admin,
        top: if is_owner {
            Top::Owner
        } else {
            Top::Position(top)
        },
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn only_the_owner_acts_on_the_owner_and_outranking_is_strict(
        (a_id, a_owner, a_admin, a_top) in (0u8..3, any::<bool>(), any::<bool>(), 0u32..4),
        (t_id, t_owner, t_admin, t_top) in (0u8..3, any::<bool>(), any::<bool>(), 0u32..4),
    ) {
        let a = party(a_id, a_owner, a_admin, a_top);
        let t = party(t_id, t_owner, t_admin, t_top);
        let owner_rule = !t.is_owner || (a.is_owner && a.id == t.id);
        let outranks = a.is_owner || t.top < a.top;
        prop_assert_eq!(act_on(&a, &t, false).is_ok(), owner_rule && outranks);
        prop_assert_eq!(
            kick_or_ban(&a, &t).is_ok(),
            a.id != t.id && owner_rule && outranks
        );
        let self_ok = owner_rule && (outranks || a.id == t.id);
        prop_assert_eq!(nickname(&a, &t).is_ok(), self_ok);
    }
}

/// Creates a role as `by` and returns its id.
fn role(net: &mut Net, by: &mut Client, name: &str, bits: P) -> Value {
    let body = json!({ "name": name, "permissions": bits.bits().to_string() });
    ok(&by.call(net, "role.create", None, body))["role_id"].clone()
}

/// Assigns `role` to `member` as `by`.
fn assign(net: &mut Net, by: &mut Client, member: &Client, role: &Value) -> Value {
    let body = json!({ "member_id": member.member, "add": [role], "remove": [] });
    by.call(net, "member.roles.update", None, body)
}

#[test]
fn moderators_cannot_act_on_the_owner_or_their_equals() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Ranks", 3);
    let bits = P::KICK_MEMBERS | P::BAN_MEMBERS | P::TIMEOUT_MEMBERS | P::MANAGE_NICKNAMES;
    let moderator = role(&mut net, &mut f.owner, "mod", bits);
    let (m0, rest) = f.members.split_first_mut().unwrap();
    ok(&assign(&mut net, &mut f.owner, m0, &moderator));
    ok(&assign(&mut net, &mut f.owner, &rest[0], &moderator));
    let owner_id = f.owner.member;
    for (kind, body) in [
        ("member.kick", json!({ "member_id": owner_id })),
        (
            "member.ban",
            json!({ "member_id": owner_id, "delete_messages_s": 0 }),
        ),
        (
            "member.timeout",
            json!({ "member_id": owner_id, "until": null }),
        ),
        (
            "member.update",
            json!({ "member_id": owner_id, "display_name": "x" }),
        ),
    ] {
        let r = m0.call(&mut net, kind, None, body);
        assert_eq!(code(&r), "FORBIDDEN", "{kind} on the owner");
        assert_eq!(r["error"]["reason"], "hierarchy");
    }
    let equal = json!({ "member_id": rest[0].member });
    let r = m0.call(&mut net, "member.kick", None, equal);
    assert_eq!(r["error"]["reason"], "hierarchy", "equal positions block");
    let r = m0.call(
        &mut net,
        "member.kick",
        None,
        json!({ "member_id": m0.member }),
    );
    assert_eq!(code(&r), "FORBIDDEN", "not self");
    let lower = json!({ "member_id": rest[1].member, "display_name": "renamed" });
    let renamed = ok(&m0.call(&mut net, "member.update", None, lower));
    assert_eq!(renamed["display_name"], "renamed");
    ok(&m0.call(
        &mut net,
        "member.kick",
        None,
        json!({ "member_id": rest[1].member }),
    ));
}

#[test]
fn own_nickname_needs_no_hierarchy_and_list_pages() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Names", 3);
    let me = f.members[0].member;
    let r = ok(&f.members[0].call(
        &mut net,
        "member.update",
        None,
        json!({ "member_id": me, "display_name": "me" }),
    ));
    assert_eq!(r["display_name"], "me");
    assert_eq!(r["state"], json!({ "t": "active" }), "own state is visible");
    let other = json!({ "member_id": f.members[1].member, "display_name": "no" });
    let denied = f.members[0].call(&mut net, "member.update", None, other);
    assert_eq!(code(&denied), "FORBIDDEN");
    // Member events go in the community's next batch (§10.5), at most every 3 s.
    net.advance(3_000);
    f.members[1].pull(&mut net);
    assert_eq!(f.members[1].events_of("member.updated").len(), 1);
    let m = &mut f.members[2];
    let first = ok(&m.call(&mut net, "member.list", None, json!({ "limit": 3 })));
    assert_eq!(first["members"].as_array().unwrap().len(), 3);
    for entry in first["members"].as_array().unwrap() {
        let own = entry["member_id"] == json!(m.member);
        assert_eq!(entry.get("state").is_some(), own, "state only for oneself");
    }
    let after = first["next"].clone();
    assert!(after.is_string(), "4 members, a second page");
    let second = ok(&m.call(
        &mut net,
        "member.list",
        None,
        json!({ "limit": 3, "after": after }),
    ));
    assert_eq!(second["members"].as_array().unwrap().len(), 1);
    assert!(second.get("next").is_none(), "last page has no next");
}
