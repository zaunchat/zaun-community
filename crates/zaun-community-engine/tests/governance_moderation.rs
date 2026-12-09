//! Moderation fixes of the spec-review round: the unban rank (S4), bulk bans and recent-join
//! listing (S11), and the reporter's identity (S12).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::grant;
use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn ban(members: &[Value]) -> Value {
    json!({ "member_ids": members, "delete_messages_s": 0 })
}

#[test]
fn a_lower_moderator_cannot_lift_a_higher_ones_ban() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Unban", 4);
    grant(&net, &f.members[0], P::BAN_MEMBERS, 3);
    grant(&net, &f.members[1], P::BAN_MEMBERS, 1);
    grant(&net, &f.members[2], P::BAN_MEMBERS, 2);
    let target = json!({ "member_id": f.members[3].member, "delete_messages_s": 0 });
    let banned = ok(&f.members[2].call(&mut net, "member.ban", None, target));
    let ban_id = banned["banned"][0]["ban_id"].clone();
    let body = json!({ "ban_id": ban_id });
    // Below the banning moderator (position 2): refused; at it, itself included: refused.
    for who in [1, 2] {
        let r = f.members[who].call(&mut net, "member.unban", None, body.clone());
        assert_eq!(code(&r), "FORBIDDEN", "member {who}");
        assert_eq!(r["error"]["reason"], "hierarchy");
    }
    ok(&f.members[0].call(&mut net, "member.unban", None, body));
}

#[test]
fn the_owners_ban_is_lifted_only_by_the_owner() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OwnerBan", 2);
    grant(&net, &f.members[0], P::BAN_MEMBERS, 5);
    let target = json!({ "member_id": f.members[1].member, "delete_messages_s": 0 });
    let banned = ok(&f.owner.call(&mut net, "member.ban", None, target));
    let body = json!({ "ban_id": banned["banned"][0]["ban_id"] });
    let r = f.members[0].call(&mut net, "member.unban", None, body.clone());
    assert_eq!(r["error"]["reason"], "hierarchy");
    ok(&f.owner.call(&mut net, "member.unban", None, body));
}

#[test]
fn a_bulk_ban_checks_each_member_and_reports_the_refused() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bulk", 4);
    grant(&net, &f.members[0], P::BAN_MEMBERS, 2);
    grant(&net, &f.members[1], P::empty(), 3);
    let ids: Vec<Value> = f.members.iter().map(|m| json!(m.member)).collect();
    let owner = json!(f.owner.member);
    let list = [&ids[..], std::slice::from_ref(&owner)].concat();
    let r = ok(&f.members[0].call(&mut net, "member.ban", None, ban(&list)));
    let banned: Vec<Value> = r["banned"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["member_id"].clone())
        .collect();
    assert_eq!(banned, vec![ids[2].clone(), ids[3].clone()]);
    assert!(r["banned"][0]["ban_id"].is_string());
    let refused = json!([
        { "member_id": ids[0], "reason": "self" },
        { "member_id": ids[1], "reason": "hierarchy" },
        { "member_id": owner, "reason": "hierarchy" },
    ]);
    assert_eq!(r["refused"], refused);
    let again = ok(&f.members[0].call(&mut net, "member.ban", None, ban(&ids[2..3])));
    assert_eq!(again["refused"][0]["reason"], "already_banned");
    let unknown = ban(&[json!("AAAAAAAAAAAAAAAAAAAAAA")]);
    let r = ok(&f.members[0].call(&mut net, "member.ban", None, unknown));
    assert_eq!(r["refused"][0]["reason"], "not_found");
    // The single form keeps refusing with the command's error.
    let one = json!({ "member_id": ids[1], "delete_messages_s": 0 });
    let r = f.members[0].call(&mut net, "member.ban", None, one);
    assert_eq!(code(&r), "FORBIDDEN");
}

#[test]
fn member_list_orders_by_join_and_filters_recent_joins() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Joins", 2);
    let before = net.clock_now();
    net.advance(1_000);
    let link = support::invite(&mut net, &mut f.owner);
    let c = f.genesis.community_id;
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    let mut early = vec![
        json!(f.owner.member),
        json!(f.members[0].member),
        json!(f.members[1].member),
    ];
    early.sort_by_key(Value::to_string);
    let o = &mut f.owner;
    let (recent, _) = page(&mut net, o, json!({ "limit": 10, "joined_after": before }));
    assert_eq!(recent, vec![json!(late.member)]);
    let (all, _) = page(&mut net, o, json!({ "limit": 10, "order": "joined" }));
    assert_eq!(all.len(), 4);
    assert_eq!(all[3], json!(late.member), "the newest join comes last");
    let mut first_three = all[..3].to_vec();
    first_three.sort_by_key(Value::to_string);
    assert_eq!(first_three, early);
    // Paging by join time continues after the last member of the previous page.
    let (first, r) = page(&mut net, o, json!({ "limit": 2, "order": "joined" }));
    assert_eq!(first, all[..2]);
    let next = json!({ "limit": 2, "order": "joined", "after": r["next"] });
    assert_eq!(page(&mut net, o, next).0, all[2..]);
}

/// `member.list` as `who`: the member ids, and the response.
fn page(net: &mut Net, who: &mut support::Client, body: Value) -> (Vec<Value>, Value) {
    let r = ok(&who.call(net, "member.list", None, body));
    let ids = r["members"].as_array().unwrap().iter();
    (ids.map(|m| m["member_id"].clone()).collect(), r)
}

#[test]
fn only_a_viewer_above_the_reported_member_learns_who_reported() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Reporter", 4);
    grant(&net, &f.members[1], P::MANAGE_REPORTS, 1);
    grant(&net, &f.members[2], P::MANAGE_REPORTS, 3);
    grant(&net, &f.members[3], P::empty(), 2);
    let reporter = json!(f.members[0].member);
    let body = json!({ "category": { "t": "rules" },
        "target": { "t": "member", "c": f.members[3].member }, "evidence_message_ids": [] });
    let id = ok(&f.members[0].call(&mut net, "report.create", None, body))["report_id"].clone();
    let get = json!({ "report_id": id });
    let seen = |net: &mut Net, who: &mut support::Client| {
        ok(&who.call(net, "report.get", None, get.clone()))["reporter_id"].clone()
    };
    assert_eq!(seen(&mut net, &mut f.members[1]), Value::Null);
    assert_eq!(seen(&mut net, &mut f.members[2]), reporter);
    assert_eq!(seen(&mut net, &mut f.owner), reporter);
    assert_eq!(
        seen(&mut net, &mut f.members[0]),
        reporter,
        "one's own report"
    );
    let low = &mut f.members[1];
    let page = ok(&low.call(&mut net, "report.list", None, json!({ "limit": 10 })));
    assert_eq!(page["reports"][0]["reporter_id"], Value::Null);
    // Nor through the event: neither its body nor its envelope names the reporter.
    low.pull(&mut net);
    let created = low.events_of("report.created");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["body"]["reporter_id"], Value::Null);
    let text = created[0].to_string();
    assert!(!text.contains(reporter.as_str().unwrap()), "{text}");
    f.members[2].pull(&mut net);
    let high = f.members[2].events_of("report.created");
    assert_eq!(high[0]["body"]["reporter_id"], reporter);
}
