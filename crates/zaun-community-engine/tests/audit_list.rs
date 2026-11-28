//! `audit.list`: permission, order, paging and the action filter (specification §8.8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "audit_db.rs"]
mod db;
mod support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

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

fn invite_twice(net: &mut Net, by: &mut Client) {
    for _ in 0..2 {
        support::invite(net, by);
    }
}

#[test]
fn needs_view_audit_log_and_lists_newest_first() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Audit", 1);
    let denied = audit(&mut net, &mut f.members[0], json!({ "limit": 10 }));
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(
        denied["error"]["missing"],
        P::VIEW_AUDIT_LOG.bits().to_string()
    );
    f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "c" }),
    );
    let page = ok(&audit(&mut net, &mut f.owner, json!({ "limit": 10 })));
    assert_eq!(actions(&page), ["channel.create", "invite.create"]);
    assert_eq!(page["has_more"], false);
    let e = &page["entries"][0];
    assert_eq!(e["actor_id"], json!(f.owner.member));
    assert_eq!(e["target"]["t"], "channel");
    assert!(e["target"]["c"].is_string());
    assert!(e["at"].as_u64().unwrap() > 0);
    let changes = e["changes"].as_array().unwrap();
    assert!(changes.contains(&json!({ "field": "name", "old": null, "new": "c" })));
}

#[test]
fn pages_with_before_and_filters_by_action() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pages", 0);
    invite_twice(&mut net, &mut f.owner);
    f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "c" }),
    );
    let first = ok(&audit(&mut net, &mut f.owner, json!({ "limit": 2 })));
    assert_eq!(actions(&first), ["channel.create", "invite.create"]);
    assert_eq!(first["has_more"], true);
    let before = first["entries"][1]["audit_id"].clone();
    let rest = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 2, "before": before }),
    ));
    assert_eq!(actions(&rest), ["invite.create", "invite.create"]);
    assert_eq!(rest["has_more"], false);
    assert_ne!(
        rest["entries"][0]["audit_id"],
        first["entries"][1]["audit_id"]
    );

    let only = ok(&audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 10, "action": "invite.create" }),
    ));
    assert_eq!(actions(&only), ["invite.create"; 3]);
    let unknown = audit(
        &mut net,
        &mut f.owner,
        json!({ "limit": 10, "action": "reaction.add" }),
    );
    assert_eq!(code(&unknown), "BAD_REQUEST");
    let stranger =
        json!({ "limit": 1, "before": zaun_community_protocol::ids::AuditId::random().unwrap() });
    assert_eq!(code(&audit(&mut net, &mut f.owner, stranger)), "NOT_FOUND");
}
