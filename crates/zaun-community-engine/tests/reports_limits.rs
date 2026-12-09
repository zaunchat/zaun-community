//! `report.create` limits (specification §8.10): the per-member rate limit, body limits,
//! targets and evidence the reporter must be able to see.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::grant;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::MemberId;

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
fn ten_reports_per_member_per_day() {
    let mut net = Net::new();
    let mut f = setup(&mut net, "Rate");
    let target = json!({ "t": "member", "c": f.members[1].member });
    for _ in 0..10 {
        ok(&report(&mut net, &mut f.members[0], target.clone(), &[]));
    }
    let limited = report(&mut net, &mut f.members[0], target.clone(), &[]);
    assert_eq!(code(&limited), "RATE_LIMITED");
    assert_eq!(limited["error"]["category"], "reports");
    assert_eq!(limited["error"]["retry_after_ms"], 86_400_000);
    // Another member is not affected.
    ok(&report(&mut net, &mut f.members[2], target.clone(), &[]));
    net.advance(86_400_001);
    ok(&report(&mut net, &mut f.members[0], target, &[]));
}

#[test]
fn bodies_targets_and_evidence_are_checked() {
    let mut net = Net::new();
    let mut f = setup(&mut net, "Body");
    let member = json!({ "t": "member", "c": f.members[1].member });
    let body = json!({ "category": { "t": "spam" }, "description": "x".repeat(2001),
        "target": member, "evidence_message_ids": [] });
    assert_eq!(
        code(&f.members[0].call(&mut net, "report.create", None, body)),
        "PAYLOAD_TOO_LARGE"
    );
    let ids: Vec<Value> = (0..21)
        .map(|i| post(&mut net, &mut f, 1, &format!("m{i}")))
        .collect();
    let resp = report(&mut net, &mut f.members[0], member.clone(), &ids);
    assert_eq!(code(&resp), "PAYLOAD_TOO_LARGE");
    ok(&report(
        &mut net,
        &mut f.members[0],
        member.clone(),
        &ids[..20],
    ));
    let me = json!({ "t": "member", "c": f.members[0].member });
    assert_eq!(
        code(&report(&mut net, &mut f.members[0], me, &[])),
        "BAD_REQUEST"
    );
    let ghost = json!({ "t": "member", "c": MemberId::random().unwrap() });
    assert_eq!(
        code(&report(&mut net, &mut f.members[0], ghost, &[])),
        "NOT_FOUND"
    );
    let gone = post(&mut net, &mut f, 1, "soon gone");
    let del = json!({ "message_id": gone });
    ok(&f.members[1].call(&mut net, "message.delete", Some(f.general), del));
    let resp = report(&mut net, &mut f.members[0], member, &[gone]);
    assert_eq!(code(&resp), "NOT_FOUND");
}
