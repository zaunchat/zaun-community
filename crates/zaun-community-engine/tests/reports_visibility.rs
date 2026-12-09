//! Who sees a report (specification §8.10, permissions §4.6): never the reported member (a
//! moderator included, the owner too), the reporter only their own, and evidence redacted
//! for a viewer who cannot view its channel.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::{grant, set_everyone};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn report(net: &mut Net, who: &mut Client, target: Value, evidence: &[Value]) -> Value {
    let body = json!({ "category": { "t": "rules" }, "target": target,
        "evidence_message_ids": evidence });
    ok(&who.call(net, "report.create", None, body))["report_id"].clone()
}

fn listed(net: &mut Net, who: &mut Client) -> Vec<Value> {
    let page = ok(&who.call(net, "report.list", None, json!({ "limit": 100 })));
    page["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["report_id"].clone())
        .collect()
}

#[test]
fn nobody_sees_reports_about_themselves() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Self", 3);
    grant(&net, &f.members[1], P::MANAGE_REPORTS, 1);
    grant(&net, &f.members[2], P::MANAGE_REPORTS, 2);
    let about_mod = json!({ "t": "member", "c": f.members[1].member });
    let id = report(&mut net, &mut f.members[0], about_mod, &[]);
    let about_owner = json!({ "t": "member", "c": f.owner.member });
    let owner_id = report(&mut net, &mut f.members[0], about_owner, &[]);
    assert!(!listed(&mut net, &mut f.members[1]).contains(&id));
    let rid = json!({ "report_id": id });
    for kind in ["report.get", "report.review"] {
        let resp = f.members[1].call(&mut net, kind, None, rid.clone());
        assert_eq!(code(&resp), "NOT_FOUND", "{kind}");
    }
    f.members[1].pull(&mut net);
    let seen: Vec<Value> = f.members[1].events_of("report.created");
    assert!(seen.iter().all(|e| e["body"]["report_id"] != id));
    assert!(!listed(&mut net, &mut f.owner).contains(&owner_id));
    let resp = f.owner.call(
        &mut net,
        "report.get",
        None,
        json!({ "report_id": owner_id }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
    // Another moderator sees both.
    let all = listed(&mut net, &mut f.members[2]);
    assert!(all.contains(&id) && all.contains(&owner_id));
    f.members[2].pull(&mut net);
    assert_eq!(f.members[2].events_of("report.created").len(), 2);
}

#[test]
fn only_moderators_and_the_reporter_can_get_a_report() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Get", 3);
    let target = json!({ "t": "member", "c": f.members[1].member });
    let id = report(&mut net, &mut f.members[0], target, &[]);
    let rid = json!({ "report_id": id });
    let own = ok(&f.members[0].call(&mut net, "report.get", None, rid.clone()));
    assert_eq!(own["status"], "open");
    for who in [1, 2] {
        let resp = f.members[who].call(&mut net, "report.get", None, rid.clone());
        assert_eq!(code(&resp), "FORBIDDEN");
    }
    let resp = f.members[0].call(&mut net, "report.review", None, rid);
    assert_eq!(code(&resp), "FORBIDDEN");
}

#[test]
fn evidence_is_a_snapshot_redacted_for_viewers_without_the_channel() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Ev", 4);
    grant(&net, &f.members[2], P::MANAGE_REPORTS, 1);
    grant(&net, &f.members[3], P::MANAGE_REPORTS | P::VIEW_CHANNEL, 2);
    grant(&net, &f.members[1], P::VIEW_CHANNEL | P::SEND_MESSAGES, 3);
    let g = Some(f.general);
    let msg = ok(&f.members[1].call(
        &mut net,
        "message.send",
        g,
        json!({ "content": "evidence" }),
    ));
    let msg = msg["message_id"].clone();
    let target = json!({ "t": "message", "c": msg });
    let id = report(
        &mut net,
        &mut f.members[0],
        target,
        std::slice::from_ref(&msg),
    );
    ok(&f.members[1].call(&mut net, "message.delete", g, json!({ "message_id": msg })));
    // @everyone loses VIEW_CHANNEL: m2 (no role grant of it) can no longer view `general`.
    let everyone = P::READ_MESSAGE_HISTORY | P::SEND_MESSAGES;
    set_everyone(&net, &f.owner, everyone);
    let rid = json!({ "report_id": id });
    let hidden = ok(&f.members[2].call(&mut net, "report.get", None, rid.clone()));
    assert_eq!(hidden["evidence"][0]["redacted"], true);
    assert!(hidden["evidence"][0].get("content_snapshot").is_none());
    let shown = ok(&f.members[3].call(&mut net, "report.get", None, rid));
    assert_eq!(shown["evidence"][0]["content_snapshot"], "evidence");
    assert!(shown["evidence"][0].get("redacted").is_none());
}
