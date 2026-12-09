//! A lockdown's `restrict_expensive` (specification §8.10, §12): history beyond the newest
//! 100 channel sequences and `member.list` paging are refused with
//! `FORBIDDEN{reason:"lockdown"}` (the channel streams resync instead) for every member but
//! the owner and the holders of `BAN_MEMBERS` or `MANAGE_SAFETY` (S11; an administrator holds
//! every bit, so it is exempt too); nothing is limited outside a lockdown.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::{db, grant};
use rusqlite::params;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MemberId};

/// `zaun_community_protocol::permissions::EXPENSIVE_HISTORY_DEPTH`.
const DEPTH: u64 = 100;
/// `zaun_community_protocol::permissions::EXPENSIVE_MEMBER_PAGE`.
const MEMBER_PAGE: usize = 50;

fn restrict(net: &mut Net, f: &mut Fixture) {
    let body = json!({ "restrictions": [{ "t": "restrict_expensive" }], "expires_in_s": 600 });
    ok(&f.owner.call(net, "moderation.lockdown.enable", None, body));
}

fn lift(net: &mut Net, f: &mut Fixture) {
    ok(&f
        .owner
        .call(net, "moderation.lockdown.disable", None, json!({})));
}

/// A `FORBIDDEN{reason:"lockdown"}` with no `missing`: no permission bit lifts it.
fn assert_lockdown(resp: &Value) {
    assert_eq!(code(resp), "FORBIDDEN", "{resp}");
    assert_eq!(resp["error"]["reason"], "lockdown");
    assert!(resp["error"].get("missing").is_none(), "{resp}");
}

fn history(net: &mut Net, who: &mut Client, ch: ChannelId, body: Value) -> Value {
    who.call(net, "message.history", Some(ch), body)
}

fn seqs(page: &Value) -> Vec<u64> {
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["sequence"].as_u64().unwrap())
        .collect()
}

/// The owner posts `n` messages to `general`; returns the channel head after them.
fn post(net: &mut Net, f: &mut Fixture, n: usize) -> u64 {
    let g = Some(f.general);
    let mut head = 0;
    for i in 0..n {
        let body = json!({ "content": format!("m{i}") });
        head = ok(&f.owner.call(net, "message.send", g, body))["sequence"]
            .as_u64()
            .unwrap();
    }
    head
}

/// Newest page, then the page below it: `(newest, older)` responses.
fn two_pages(net: &mut Net, who: &mut Client, ch: ChannelId) -> (Value, Value) {
    let first = ok(&history(net, who, ch, json!({ "limit": 100 })));
    let lowest = seqs(&first)[0];
    let older = history(net, who, ch, json!({ "before": lowest, "limit": 100 }));
    (first, older)
}

fn stream(ch: ChannelId, after: u64) -> Value {
    json!({ "stream": "channel", "channel_id": ch, "after": after, "limit": 10 })
}

fn resume(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    let body = json!({ "member_after": 0, "channels": [{ "channel_id": ch, "after": 0 }] });
    ok(&who.call(net, "sync.resume", None, body))
}

/// `who` reads `ch` to its oldest message (`≤ cut`) by every path: paging back, reading
/// forward from 0, the channel stream and `sync.resume`.
fn reads_everything(net: &mut Net, who: &mut Client, ch: ChannelId, cut: u64) {
    let (first, older) = two_pages(net, who, ch);
    assert_eq!(first["has_more"], true);
    assert!(seqs(&ok(&older)).iter().any(|s| *s <= cut));
    let forward = ok(&history(net, who, ch, json!({ "after": 0, "limit": 10 })));
    assert!(seqs(&forward).iter().all(|s| *s <= cut));
    ok(&who.call(net, "sync.events", None, stream(ch, 0)));
    assert_eq!(resume(net, who, ch)["resync"], json!([]));
}

#[test]
fn history_beyond_the_line_is_refused_only_during_the_lockdown() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Deep", 3);
    grant(&net, &f.members[1], P::ADMINISTRATOR, 2);
    grant(&net, &f.members[2], P::MANAGE_SAFETY, 1);
    let head = post(&mut net, &mut f, 110);
    let (g, cut) = (f.general, head - DEPTH);
    net.advance(60_000);

    // No lockdown: every path reaches the oldest message.
    reads_everything(&mut net, &mut f.members[0], g, cut);

    restrict(&mut net, &mut f);
    let public = ok(&f.members[0].call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert_eq!(
        public["lockdown"]["restrictions_affecting_you"],
        json!([{ "t": "restrict_expensive" }])
    );
    for i in 0..1 {
        let who = &mut f.members[i];
        let (first, older) = two_pages(&mut net, who, g);
        assert!(seqs(&first).iter().all(|s| *s > cut), "member {i}");
        assert_eq!(
            first["has_more"], true,
            "older messages exist but are withheld"
        );
        assert_lockdown(&older);
        // A page that straddles the line is shortened to it, with `has_more`.
        let straddle = ok(&history(
            &mut net,
            who,
            g,
            json!({ "before": cut + 6, "limit": 50 }),
        ));
        assert_eq!(seqs(&straddle), (cut + 1..cut + 6).collect::<Vec<_>>());
        assert_eq!(straddle["has_more"], true);
        // Reading forward from beyond the line is refused; from inside it is served.
        assert_lockdown(&history(
            &mut net,
            who,
            g,
            json!({ "after": 0, "limit": 10 }),
        ));
        let inside = ok(&history(
            &mut net,
            who,
            g,
            json!({ "after": cut, "limit": 10 }),
        ));
        assert_eq!(seqs(&inside)[0], cut + 1);
        // The channel stream treats the line as the end of its retained range.
        let resp = who.call(&mut net, "sync.events", None, stream(g, 0));
        assert_eq!(code(&resp), "RESYNC_REQUIRED", "member {i}");
        ok(&who.call(&mut net, "sync.events", None, stream(g, cut)));
        let resync = &resume(&mut net, who, g)["resync"];
        assert_eq!(resync, &json!([{ "stream": "channel", "channel_id": g }]));
    }
    // The owner is exempt, and so are a `MANAGE_SAFETY` holder cleaning up a raid and an
    // administrator (S11).
    reads_everything(&mut net, &mut f.owner, g, cut);
    reads_everything(&mut net, &mut f.members[1], g, cut);
    reads_everything(&mut net, &mut f.members[2], g, cut);

    net.advance(60_000);
    lift(&mut net, &mut f);
    reads_everything(&mut net, &mut f.members[0], g, cut);
}

#[test]
fn a_channel_within_the_line_is_not_limited() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Shallow", 1);
    let head = post(&mut net, &mut f, 5);
    assert!(head <= DEPTH);
    restrict(&mut net, &mut f);
    let (g, who) = (f.general, &mut f.members[0]);
    let below = ok(&history(
        &mut net,
        who,
        g,
        json!({ "before": 1, "limit": 10 }),
    ));
    assert_eq!(seqs(&below), Vec::<u64>::new());
    let forward = ok(&history(
        &mut net,
        who,
        g,
        json!({ "after": 0, "limit": 10 }),
    ));
    assert_eq!(seqs(&forward).len(), 5);
    ok(&who.call(&mut net, "sync.events", None, stream(g, 0)));
    assert_eq!(resume(&mut net, who, g)["resync"], json!([]));
}

/// Adds `n` active members straight into the database (the admission rate limits would
/// otherwise make a large community slow to build).
fn seed_members(net: &Net, who: &Client, n: usize) {
    let conn = db(net);
    let c = who.community.unwrap();
    for _ in 0..n {
        let m = MemberId::random().unwrap();
        conn.execute(
            "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
             nickname, state, requested_at, joined_at) \
             VALUES (?1, ?2, randomblob(32), randomblob(32), 'seeded', 'active', 0, 0)",
            params![c.as_bytes(), m.as_bytes()],
        )
        .unwrap();
        // Lockdown events are journalled to every member's stream.
        conn.execute(
            "INSERT INTO member_counters (community_id, member_id) VALUES (?1, ?2)",
            params![c.as_bytes(), m.as_bytes()],
        )
        .unwrap();
    }
}

fn list(net: &mut Net, who: &mut Client, body: Value) -> Value {
    who.call(net, "member.list", None, body)
}

fn listed(page: &Value) -> usize {
    page["members"].as_array().unwrap().len()
}

#[test]
fn member_list_paging_is_refused_only_during_the_lockdown() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Roll", 4);
    grant(&net, &f.members[1], P::ADMINISTRATOR, 2);
    grant(&net, &f.members[2], P::MANAGE_SAFETY, 1);
    grant(&net, &f.members[3], P::BAN_MEMBERS, 3);
    seed_members(&net, &f.owner, 60);
    let total = 65;

    // No lockdown: one large page, or small pages followed with `after`.
    let all = ok(&list(&mut net, &mut f.members[0], json!({ "limit": 200 })));
    assert_eq!(listed(&all), total);
    assert!(all.get("next").is_none());
    let small = ok(&list(&mut net, &mut f.members[0], json!({ "limit": 2 })));
    let next = json!({ "limit": 2, "after": small["next"] });
    ok(&list(&mut net, &mut f.members[0], next.clone()));

    restrict(&mut net, &mut f);
    for i in 0..1 {
        let who = &mut f.members[i];
        let first = ok(&list(&mut net, who, json!({ "limit": 200 })));
        assert_eq!(listed(&first), MEMBER_PAGE, "member {i}");
        assert!(first["next"].is_string(), "more members exist");
        let small = ok(&list(&mut net, who, json!({ "limit": 2 })));
        assert_eq!(listed(&small), 2);
        assert_lockdown(&list(&mut net, who, next.clone()));
    }
    // The owner is exempt, and so are administrators, `MANAGE_SAFETY` and `BAN_MEMBERS`
    // holders (S11).
    for who in std::iter::once(&mut f.owner).chain(f.members.iter_mut().skip(1)) {
        let page = ok(&list(&mut net, who, json!({ "limit": 200 })));
        assert_eq!(listed(&page), total);
        ok(&list(&mut net, who, next.clone()));
    }
    let public = ok(&f.members[3].call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert_eq!(public["lockdown"]["restrictions_affecting_you"], json!([]));

    lift(&mut net, &mut f);
    let all = ok(&list(&mut net, &mut f.members[0], json!({ "limit": 200 })));
    assert_eq!(listed(&all), total);
    ok(&list(&mut net, &mut f.members[0], next));
}

#[test]
fn reactions_and_report_evidence_keep_to_the_same_line() {
    let mut net = Net::new();
    let mut f = community(&mut net, "ExpensiveReads", 1);
    let g = Some(f.general);
    let first = ok(&f
        .owner
        .call(&mut net, "message.send", g, json!({ "content": "old" })));
    let old = first["message_id"].clone();
    post(&mut net, &mut f, DEPTH as usize + 5);
    let react = |net: &mut Net, who: &mut Client| {
        who.call(
            net,
            "reaction.add",
            g,
            json!({ "message_id": old, "emoji": "👍" }),
        )
    };
    let report = |net: &mut Net, who: &mut Client| {
        let body = json!({ "category": { "t": "rules" },
            "target": { "t": "message", "c": old }, "evidence_message_ids": [] });
        who.call(net, "report.create", None, body)
    };
    restrict(&mut net, &mut f);
    // Beyond the line, the message is out of reach as in `message.history`.
    assert_eq!(code(&react(&mut net, &mut f.members[0])), "NOT_FOUND");
    assert_eq!(code(&report(&mut net, &mut f.members[0])), "NOT_FOUND");
    lift(&mut net, &mut f);
    ok(&react(&mut net, &mut f.members[0]));
    ok(&report(&mut net, &mut f.members[0]));
}
