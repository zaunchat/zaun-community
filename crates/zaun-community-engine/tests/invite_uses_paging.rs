//! `invite.uses` and the `next` cursors of `invite.list` / `invite.uses` (specification §8.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::audit_db as db;
use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{InviteId, MemberId};

fn uses(net: &mut Net, by: &mut Client, body: Value) -> Value {
    by.call(net, "invite.uses", None, body)
}

fn member_ids(page: &Value) -> Vec<MemberId> {
    serde_json::from_value(Value::Array(
        page["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["member_id"].clone())
            .collect(),
    ))
    .unwrap()
}

/// The fixture's one invitation (every member joined through it).
fn fixture_invite(net: &mut Net, owner: &mut Client) -> InviteId {
    let list = ok(&owner.call(net, "invite.list", None, json!({ "limit": 10 })));
    serde_json::from_value(list["invites"][0]["invite_id"].clone()).unwrap()
}

#[test]
fn lists_members_admitted_through_the_invitation_with_next() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Uses", 3);
    let inv = fixture_invite(&mut net, &mut f.owner);
    let mut joined: Vec<MemberId> = f.members.iter().map(|m| m.member.unwrap()).collect();
    joined.sort();
    let first = ok(&uses(
        &mut net,
        &mut f.owner,
        json!({ "invite_id": inv, "limit": 2 }),
    ));
    assert_eq!(member_ids(&first), joined[..2]);
    assert_eq!(first["members"][0]["state"], json!({ "t": "active" }));
    assert_eq!(first["members"][0]["joined_at"], net.clock_now());
    assert_eq!(first["next"], json!(joined[1]));
    let rest = ok(&uses(
        &mut net,
        &mut f.owner,
        json!({ "invite_id": inv, "limit": 2, "after": first["next"] }),
    ));
    assert_eq!(member_ids(&rest), joined[2..]);
    assert!(rest.get("next").is_none());

    // Revoked invitations stay queryable; unknown ones are NOT_FOUND.
    ok(&f
        .owner
        .call(&mut net, "invite.revoke", None, json!({ "invite_id": inv })));
    let after = ok(&uses(
        &mut net,
        &mut f.owner,
        json!({ "invite_id": inv, "limit": 10 }),
    ));
    assert_eq!(member_ids(&after), joined);
    let unknown = json!({ "invite_id": InviteId::random().unwrap(), "limit": 10 });
    assert_eq!(code(&uses(&mut net, &mut f.owner, unknown)), "NOT_FOUND");
    let fresh = support::invite(&mut net, &mut f.owner);
    assert!(!fresh.is_empty());
    let list = ok(&f
        .owner
        .call(&mut net, "invite.list", None, json!({ "limit": 10 })));
    let new_inv = list["invites"][0]["invite_id"].clone();
    let none = ok(&uses(
        &mut net,
        &mut f.owner,
        json!({ "invite_id": new_inv, "limit": 10 }),
    ));
    assert_eq!(none["members"], json!([]));
}

#[test]
fn needs_manage_invites() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Perm", 1);
    let c = f.genesis.community_id;
    let inv = fixture_invite(&mut net, &mut f.owner);
    let denied = uses(
        &mut net,
        &mut f.members[0],
        json!({ "invite_id": inv, "limit": 10 }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(
        denied["error"]["missing"],
        P::MANAGE_INVITES.bits().to_string()
    );
    db::grant(
        &net.path,
        c,
        f.members[0].member.unwrap(),
        P::MANAGE_INVITES,
        70,
    );
    let page = ok(&uses(
        &mut net,
        &mut f.members[0],
        json!({ "invite_id": inv, "limit": 10 }),
    ));
    assert_eq!(member_ids(&page), [f.members[0].member.unwrap()]);
}

#[test]
fn invite_list_pages_with_next() {
    let mut net = Net::new();
    let mut f = community(&mut net, "List", 0);
    for _ in 0..2 {
        support::invite(&mut net, &mut f.owner);
    }
    let first = ok(&f
        .owner
        .call(&mut net, "invite.list", None, json!({ "limit": 2 })));
    assert_eq!(first["invites"].as_array().unwrap().len(), 2);
    assert_eq!(first["next"], first["invites"][1]["invite_id"]);
    let rest = ok(&f.owner.call(
        &mut net,
        "invite.list",
        None,
        json!({ "limit": 2, "after": first["next"] }),
    ));
    assert_eq!(rest["invites"].as_array().unwrap().len(), 1);
    assert!(rest.get("next").is_none());
    let exact = ok(&f
        .owner
        .call(&mut net, "invite.list", None, json!({ "limit": 3 })));
    assert!(exact.get("next").is_none(), "no empty trailing page");
}

#[test]
fn redeem_names_the_community() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Named", 0);
    let link = support::invite(&mut net, &mut f.owner);
    let mut joiner = net.connect("joiner");
    let resp = ok(&joiner.redeem(&mut net, f.genesis.community_id, &link, "j"));
    assert_eq!(resp["community_id"], json!(f.genesis.community_id));
}
