//! `report.*` workflow (specification §8.10): create, review, resolve and list paging.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::{audit_actions, grant};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

/// m0 reporter, m1 author, m2 and m3 moderators.
fn setup(net: &mut Net, name: &str) -> Fixture {
    let f = community(net, name, 4);
    grant(net, &f.members[2], P::MANAGE_REPORTS, 2);
    grant(net, &f.members[3], P::MANAGE_REPORTS, 3);
    f
}

fn post(net: &mut Net, f: &mut Fixture, who: usize, text: &str) -> Value {
    let g = Some(f.general);
    let resp = f.members[who].call(net, "message.send", g, json!({ "content": text }));
    net.advance(1_100);
    ok(&resp)["message_id"].clone()
}

fn report(net: &mut Net, who: &mut Client, target: Value, evidence: &[Value]) -> Value {
    let body = json!({ "category": { "t": "harassment" }, "description": "rude",
        "target": target, "evidence_message_ids": evidence });
    who.call(net, "report.create", None, body)
}

#[test]
fn a_report_goes_open_reviewing_resolved() {
    let mut net = Net::new();
    let mut f = setup(&mut net, "Flow");
    let msg = post(&mut net, &mut f, 1, "you are rude");
    let target = json!({ "t": "message", "c": msg });
    let id = ok(&report(
        &mut net,
        &mut f.members[0],
        target,
        std::slice::from_ref(&msg),
    ))["report_id"]
        .clone();
    for m in &mut f.members {
        m.pull(&mut net);
    }
    let created = f.members[2].events_of("report.created");
    assert_eq!(
        created[0]["body"]["evidence"][0]["content_snapshot"],
        "you are rude"
    );
    assert!(f.members[0].events_of("report.created").is_empty());
    assert!(f.members[1].events_of("report.created").is_empty());
    let rid = json!({ "report_id": id });
    let r = ok(&f.members[2].call(&mut net, "report.review", None, rid.clone()));
    assert_eq!(r["status"], "reviewing");
    let again = f.members[3].call(&mut net, "report.review", None, rid.clone());
    assert_eq!(code(&again), "CONFLICT");
    assert_eq!(again["error"]["reason"], "invalid_state");
    let body = json!({ "report_id": id, "outcome": { "t": "no_action" }, "note": "fine" });
    let r = ok(&f.members[3].call(&mut net, "report.resolve", None, body.clone()));
    assert_eq!(r["status"], "resolved");
    assert_eq!(r["resolution"]["actor_id"], json!(f.members[3].member));
    assert_eq!(r["resolution"]["note"], "fine");
    let again = f.members[2].call(&mut net, "report.resolve", None, body);
    assert_eq!(again["error"]["reason"], "invalid_state");
    // The reporter sees the status of their own report, not the resolution.
    let own = ok(&f.members[0].call(&mut net, "report.get", None, rid));
    assert_eq!(own["status"], "resolved");
    assert!(own.get("resolution").is_none());
    f.members[2].pull(&mut net);
    assert_eq!(f.members[2].events_of("report.updated").len(), 2);
    let actions = audit_actions(&net, &f.owner);
    assert!(
        actions.contains(&"report.review".into()) && actions.contains(&"report.resolve".into())
    );
}

#[test]
fn list_pages_with_next_and_filters_by_status() {
    let mut net = Net::new();
    let mut f = setup(&mut net, "List");
    let target = json!({ "t": "member", "c": f.members[1].member });
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(
            ok(&report(&mut net, &mut f.members[0], target.clone(), &[]))["report_id"].clone(),
        );
        net.advance(1);
    }
    let page = ok(&f.members[2].call(&mut net, "report.list", None, json!({ "limit": 2 })));
    assert_eq!(page["reports"].as_array().unwrap().len(), 2);
    assert_eq!(page["next"], ids[1]);
    let body = json!({ "limit": 2, "after": page["next"] });
    let last = ok(&f.members[2].call(&mut net, "report.list", None, body));
    assert_eq!(last["reports"][0]["report_id"], ids[2]);
    assert!(last.get("next").is_none());
    ok(&f.members[2].call(
        &mut net,
        "report.review",
        None,
        json!({ "report_id": ids[1] }),
    ));
    let body = json!({ "limit": 10, "status": "reviewing" });
    let reviewing = ok(&f.members[2].call(&mut net, "report.list", None, body));
    assert_eq!(reviewing["reports"].as_array().unwrap().len(), 1);
    let denied = f.members[0].call(&mut net, "report.list", None, json!({ "limit": 1 }));
    assert_eq!(code(&denied), "FORBIDDEN");
}
