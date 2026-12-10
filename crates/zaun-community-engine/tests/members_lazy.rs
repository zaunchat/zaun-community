//! Loading only what a client shows (`members.lazy`, specification §8.3, §10.1,
//! §10.5): `member.get_many`, paged `presence.list` with member objects, the snapshot's
//! `member_count`, snapshot pages that fill the byte budget, and role events journaled to
//! every admitted member at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Net, code, community, ok};

fn online(net: &mut Net, f: &mut support::Fixture) {
    for m in &mut f.members {
        signal(
            net,
            m,
            "signal.presence",
            None,
            json!({ "status": { "t": "online" } }),
        );
    }
    net.advance(3_001);
}

fn ids(list: &Value, key: &str) -> Vec<String> {
    list[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["member_id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn get_many_answers_members_in_order_and_names_the_missing() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Many", 3);
    let a = f.members[2].member.unwrap();
    let b = f.members[0].member.unwrap();
    let gone = f.members[1].member.unwrap();
    ok(&f.members[1].call(&mut net, "community.leave", None, json!({})));
    let unknown = "7u7u7u7u7u7u7u7u7u7u7g";
    let got = ok(&f.owner.call(
        &mut net,
        "member.get_many",
        None,
        json!({ "member_ids": [a, gone, b, unknown] }),
    ));
    let names: Vec<&str> = got["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["member 2", "member 0"]);
    assert_eq!(got["missing"].as_array().unwrap().len(), 2);
    assert_eq!(got["missing"][0], json!(gone));
}

#[test]
fn get_many_refuses_empty_repeated_and_too_long_lists() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bad", 1);
    let a = f.members[0].member.unwrap();
    for (body, want) in [
        (json!({ "member_ids": [] }), "BAD_REQUEST"),
        (json!({ "member_ids": [a, a] }), "BAD_REQUEST"),
        (json!({ "member_ids": vec![a; 101] }), "PAYLOAD_TOO_LARGE"),
    ] {
        let r = f.owner.call(&mut net, "member.get_many", None, body);
        assert_eq!(code(&r), want);
    }
}

#[test]
fn presence_list_pages_with_member_objects_and_a_count() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pages", 5);
    online(&mut net, &mut f);
    let whole = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert_eq!(ids(&whole, "presences").len(), 5);
    assert_eq!(whole["count"], 5);
    assert_eq!(whole["member_count"], 6, "the owner and five members");
    assert!(whole.get("next").is_none());
    assert!(whole.get("members").is_none());

    let mut seen = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = ok(&f.owner.call(
            &mut net,
            "presence.list",
            None,
            json!({ "limit": 2, "members": true, "after": after }),
        ));
        assert_eq!(page["count"], 5);
        let listed = ids(&page, "presences");
        assert!(listed.len() <= 2);
        assert_eq!(
            ids(&page, "members"),
            listed,
            "one member object per presence"
        );
        seen.extend(listed);
        match page.get("next") {
            Some(next) => after = next.clone(),
            None => break,
        }
    }
    assert_eq!(
        seen,
        ids(&whole, "presences"),
        "the pages are the whole list, in order"
    );
}

#[test]
fn presence_list_refuses_a_page_over_200() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Limit", 1);
    let r = f
        .owner
        .call(&mut net, "presence.list", None, json!({ "limit": 201 }));
    assert_eq!(code(&r), "BAD_REQUEST");
}

#[test]
fn the_snapshot_counts_admitted_members() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Count", 4);
    ok(&f.members[3].call(&mut net, "community.leave", None, json!({})));
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "community" }),
    ));
    assert_eq!(
        page["items"][0]["member_count"], 4,
        "the owner and three members"
    );
}

#[test]
fn role_events_reach_every_admitted_member_at_its_next_sequence() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Roles", 3);
    let heads: Vec<u64> = f
        .members
        .iter_mut()
        .map(|m| {
            let page = ok(&m.call(
                &mut net,
                "sync.events",
                None,
                json!({ "stream": "member", "after": 0, "limit": 200 }),
            ));
            page["events"]
                .as_array()
                .unwrap()
                .last()
                .map_or(0, |e| e["sequence"].as_u64().unwrap())
        })
        .collect();
    ok(&f
        .owner
        .call(&mut net, "role.create", None, json!({ "name": "Regulars" })));
    for (m, head) in f.members.iter_mut().zip(heads) {
        let page = ok(&m.call(
            &mut net,
            "sync.events",
            None,
            json!({ "stream": "member", "after": head, "limit": 200 }),
        ));
        let events = page["events"].as_array().unwrap();
        assert_eq!(events[0]["type"], "role.created");
        assert_eq!(
            events[0]["sequence"],
            head + 1,
            "no gap in the member's stream"
        );
    }
}

#[test]
fn a_snapshot_page_without_limit_takes_what_fits() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Wide", 1);
    for k in 0..120 {
        let body = json!({ "kind": { "t": "text" }, "name": format!("room-{k}") });
        loop {
            let r = f.owner.call(&mut net, "channel.create", None, body.clone());
            if r["ok"] == true || code(&r) != "RATE_LIMITED" {
                ok(&r);
                break;
            }
            net.advance(1_000);
        }
    }
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels" }),
    ));
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        121,
        "general and 120 more"
    );
    assert!(page.get("next").is_none());
    let paged = ok(&f.members[0].call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels", "limit": 100 }),
    ));
    assert_eq!(paged["items"].as_array().unwrap().len(), 100);
    assert!(paged.get("next").is_some());
}
