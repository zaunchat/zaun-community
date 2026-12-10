//! The id-paged lists never exceed a frame either (specification §12, `PAGE_BYTES`):
//! `sync.snapshot`, `member.list`, `member.bans`, `audit.list` and `membership.pending` stop at their byte
//! budget, always with at least one item, and their continuation (`next`, `has_more`) reaches
//! every item. Every test fills the list with the largest items the limits allow: texts of
//! control characters, which JSON writes as six bytes each.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{open_community, request};
use serde_json::{Value, json};
use support::{Client, Net, community, invite, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::limits::{
    CHANNEL_TOPIC_MAX, PAGE_BYTES, REASON_MAX, REQUEST_NOTE_MAX, ROLES_PER_COMMUNITY,
};
use zaun_community_protocol::signed::{AdmissionMode, VerificationLevel};

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        ..EngineConfig::default()
    })
}

/// `n` scalars that JSON writes in `6 * n` bytes.
fn heavy(n: usize) -> String {
    "\u{1}".repeat(n)
}

/// Pages through `kind` with `limit`, `cursor` naming where the next page starts (from the
/// page just read), until `done`; every page fits `PAGE_BYTES` and holds at least one item.
/// The items in order, and how many pages there were.
fn page_all(
    net: &mut Net,
    who: &mut Client,
    kind: &str,
    first: Value,
    items: &str,
    next: impl Fn(&Value, &[Value]) -> Option<(&'static str, Value)>,
) -> (Vec<Value>, usize) {
    let mut body = first;
    let mut all = Vec::new();
    let mut pages = 0;
    loop {
        let page = ok(&who.call(net, kind, None, body.clone()));
        pages += 1;
        let list = page[items].as_array().unwrap().clone();
        assert!(!list.is_empty(), "{kind}: an empty page");
        let len = serde_json::to_string(&page).unwrap().len();
        assert!(len <= PAGE_BYTES, "{kind}: a page of {len} bytes");
        all.extend(list.iter().cloned());
        match next(&page, &list) {
            Some((field, cursor)) => body[field] = cursor,
            None => break,
        }
        assert!(pages < 100, "{kind}: no progress");
    }
    (all, pages)
}

#[test]
fn snapshot_pages_of_the_largest_channels_fit_a_frame() {
    let mut net = net();
    let mut f = community(&mut net, "Big", 0);
    let topic = heavy(CHANNEL_TOPIC_MAX);
    let mut made = Vec::new();
    for i in 0..60 {
        let body = json!({ "kind": { "t": "text" }, "name": format!("c{i}"), "topic": topic });
        let ch = ok(&f.owner.call(&mut net, "channel.create", None, body));
        made.push(ch["channel_id"].clone());
        net.advance(1_100);
    }
    let (items, pages) = page_all(
        &mut net,
        &mut f.owner,
        "sync.snapshot",
        json!({ "part": "channels", "limit": 100 }),
        "items",
        |page, _| page.get("next").map(|n| ("after", n.clone())),
    );
    // 60 channels of about 6 KiB each are more than a frame: the pages were cut by size.
    assert!(pages >= 3, "{pages} pages");
    let ids: Vec<Value> = items.iter().map(|c| c["channel_id"].clone()).collect();
    let mut unique = ids.clone();
    unique.sort_by_key(ToString::to_string);
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "no channel twice");
    for id in &made {
        assert!(ids.contains(id), "every channel listed");
    }
    let notes = net.engine.take_diagnostics();
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn ban_and_audit_pages_of_the_largest_reasons_fit_a_frame() {
    let mut net = net();
    let mut f = community(&mut net, "Bans", 0);
    let c = f.genesis.community_id;
    let link = invite(&mut net, &mut f.owner);
    for i in 0..100 {
        let mut m = net.connect(&format!("m{i}"));
        ok(&m.redeem(&mut net, c, &link, &format!("member {i}")));
        f.members.push(m);
        // Past the invitation's redemption rate.
        net.advance(2_100);
    }
    let reason = heavy(REASON_MAX);
    let mut banned = Vec::new();
    for m in &f.members {
        let body = json!({ "member_id": m.member, "reason": reason, "delete_messages_s": 0 });
        banned.push(
            ok(&f.owner.call(&mut net, "member.ban", None, body))["banned"][0]["ban_id"].clone(),
        );
        net.advance(1_100);
    }

    let (bans, pages) = page_all(
        &mut net,
        &mut f.owner,
        "member.bans",
        json!({ "limit": 100 }),
        "bans",
        |page, _| page.get("next").map(|n| ("after", n.clone())),
    );
    assert!(pages >= 3, "{pages} pages");
    let mut ids: Vec<Value> = bans.iter().map(|b| b["ban_id"].clone()).collect();
    let listed = ids.len();
    ids.sort_by_key(ToString::to_string);
    ids.dedup();
    assert_eq!(ids.len(), listed, "no ban twice");
    banned.sort_by_key(ToString::to_string);
    assert_eq!(ids, banned, "every ban listed");

    let (entries, pages) = page_all(
        &mut net,
        &mut f.owner,
        "audit.list",
        json!({ "limit": 100, "action": "member.ban" }),
        "entries",
        |page, list| {
            (page["has_more"] == true).then(|| ("before", list[list.len() - 1]["audit_id"].clone()))
        },
    );
    assert!(pages >= 3, "{pages} pages");
    assert_eq!(
        entries.len(),
        banned.len(),
        "every ban audited and listed once"
    );
    let notes = net.engine.take_diagnostics();
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn pending_pages_of_the_largest_notes_fit_a_frame() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(
        &mut net,
        AdmissionMode::ApprovalRequired,
        VerificationLevel::None,
    );
    let c = owner.community.unwrap();
    let note = heavy(REQUEST_NOTE_MAX);
    let mut asked = Vec::new();
    for i in 0..100 {
        let mut a = net.connect(&format!("a{i}"));
        ok(&request(&mut net, &mut a, c, Some(&note)));
        asked.push(json!(a.member));
        net.advance(1_100);
    }
    let (members, pages) = page_all(
        &mut net,
        &mut owner,
        "membership.pending",
        json!({ "limit": 100 }),
        "members",
        |page, _| page.get("next").map(|n| ("after", n.clone())),
    );
    assert!(pages >= 3, "{pages} pages");
    let mut ids: Vec<Value> = members.iter().map(|m| m["member_id"].clone()).collect();
    let listed = ids.len();
    ids.sort_by_key(ToString::to_string);
    ids.dedup();
    assert_eq!(ids.len(), listed, "no request twice");
    asked.sort_by_key(ToString::to_string);
    assert_eq!(ids, asked, "every request listed");
    let notes = net.engine.take_diagnostics();
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn member_pages_of_members_with_every_role_fit_a_frame() {
    let mut net = net();
    let mut f = community(&mut net, "Roles", 0);
    let c = f.genesis.community_id;
    let link = invite(&mut net, &mut f.owner);
    for i in 0..40 {
        let mut m = net.connect(&format!("m{i}"));
        ok(&m.redeem(&mut net, c, &link, &heavy(32)));
        f.members.push(m);
        net.advance(2_100);
    }
    // `@everyone` is one of the `ROLES_PER_COMMUNITY`.
    let mut roles = Vec::new();
    for i in 1..ROLES_PER_COMMUNITY {
        let body = json!({ "name": format!("r{i}"), "permissions": "0" });
        roles.push(ok(&f.owner.call(&mut net, "role.create", None, body))["role_id"].clone());
        net.advance(1_100);
    }
    for m in &f.members {
        let body = json!({ "member_id": m.member, "add": roles, "remove": [] });
        ok(&f.owner.call(&mut net, "member.roles.update", None, body));
        net.advance(1_100);
    }
    let (members, pages) = page_all(
        &mut net,
        &mut f.owner,
        "member.list",
        json!({ "limit": 200 }),
        "members",
        |page, _| page.get("next").map(|n| ("after", n.clone())),
    );
    assert!(pages >= 2, "{pages} pages");
    let mut ids: Vec<Value> = members.iter().map(|m| m["member_id"].clone()).collect();
    let listed = ids.len();
    ids.sort_by_key(ToString::to_string);
    ids.dedup();
    assert_eq!(ids.len(), listed, "no member twice");
    assert_eq!(
        listed,
        f.members.len() + 1,
        "every member and the owner listed"
    );
    assert!(net.engine.take_diagnostics().is_empty());
}
