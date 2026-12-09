//! Role positions stay dense (permissions §2.1) and deleting a role removes its assignments
//! and overrides (§4.2), with visibility changes (specification §9.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn create(net: &mut Net, by: &mut Client, name: &str) -> Value {
    ok(&by.call(net, "role.create", None, json!({ "name": name })))["role_id"].clone()
}

/// `(role_id, position)` of every role but `@everyone`, by position.
fn positions(net: &mut Net, by: &mut Client) -> Vec<(Value, u64)> {
    let roles = ok(&by.call(net, "sync.snapshot", None, json!({ "part": "roles" })));
    let mut out: Vec<(Value, u64)> = roles["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["position"] != 0)
        .map(|r| (r["role_id"].clone(), r["position"].as_u64().unwrap()))
        .collect();
    out.sort_by_key(|(_, p)| *p);
    out
}

#[test]
fn reorder_keeps_positions_dense() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Order", 1);
    let a = create(&mut net, &mut f.owner, "a");
    let b = create(&mut net, &mut f.owner, "b");
    let c = create(&mut net, &mut f.owner, "c");
    let ranks = |p: &[(Value, u64)]| p.iter().map(|(_, n)| *n).collect::<Vec<_>>();
    assert_eq!(ranks(&positions(&mut net, &mut f.owner)), [1, 2, 3]);
    let body =
        json!({ "positions": [{ "role_id": a, "position": 10 }, { "role_id": c, "position": 1 }] });
    ok(&f.owner.call(&mut net, "role.reorder", None, body));
    let now = positions(&mut net, &mut f.owner);
    assert_eq!(now, vec![(c.clone(), 1), (b.clone(), 2), (a.clone(), 3)]);
    let clash = json!({ "positions": [{ "role_id": a, "position": 2 }] });
    assert_eq!(
        code(&f.owner.call(&mut net, "role.reorder", None, clash)),
        "BAD_REQUEST"
    );
    let denied =
        json!({ "positions": [{ "role_id": a, "position": 1 }, { "role_id": c, "position": 3 }] });
    assert_eq!(
        code(&f.members[0].call(&mut net, "role.reorder", None, denied)),
        "FORBIDDEN"
    );
    f.members[0].pull(&mut net);
    let moved = f.members[0].events_of("role.reordered");
    assert_eq!(
        moved.last().unwrap()["body"]["positions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    ok(&f
        .owner
        .call(&mut net, "role.delete", None, json!({ "role_id": b })));
    assert_eq!(positions(&mut net, &mut f.owner), vec![(c, 1), (a, 2)]);
}

#[test]
fn deleting_a_role_removes_its_assignments_and_overrides() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Secret", 1);
    let role = create(&mut net, &mut f.owner, "insiders");
    let m = f.members[0].member;
    let add = json!({ "member_id": m, "add": [role], "remove": [] });
    ok(&f.owner.call(&mut net, "member.roles.update", None, add));
    let deny = P::VIEW_CHANNEL.bits().to_string();
    let overrides = json!([
        { "target": { "t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA" }, "allow": "0", "deny": deny },
        { "target": { "t": "role", "c": role }, "allow": deny, "deny": "0" },
    ]);
    let body = json!({ "kind": { "t": "text" }, "name": "secret", "overrides": overrides });
    let ch = ok(&f.owner.call(&mut net, "channel.create", None, body))["channel_id"].clone();
    let m0 = &mut f.members[0];
    m0.pull(&mut net);
    assert_eq!(
        m0.events_of("channel.created").len(),
        1,
        "an insider sees the channel"
    );

    ok(&f
        .owner
        .call(&mut net, "role.delete", None, json!({ "role_id": role })));
    let m0 = &mut f.members[0];
    m0.pull(&mut net);
    let lost = m0.events_of("channel.deleted");
    assert_eq!(lost.len(), 1);
    assert_eq!(
        lost[0]["body"],
        json!({ "channel_id": ch, "reason": "access_lost" })
    );
    assert_eq!(m0.events_of("role.deleted")[0]["body"]["role_id"], role);
    let me = ok(&m0.call(&mut net, "member.get", None, json!({ "member_id": m })));
    assert_eq!(me["role_ids"], json!([]), "the assignment is gone");
    let snap = ok(&f.owner.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels" }),
    ));
    let secret = snap["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel_id"] == ch)
        .unwrap();
    assert_eq!(
        secret["overrides"].as_array().unwrap().len(),
        1,
        "only @everyone's deny is left"
    );
    let again = f
        .owner
        .call(&mut net, "role.delete", None, json!({ "role_id": role }));
    assert_eq!(code(&again), "NOT_FOUND");
}
