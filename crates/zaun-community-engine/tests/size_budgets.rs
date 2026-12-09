//! Paged responses never exceed a frame (specification §12, `PAGE_BYTES`): `message.history`,
//! `sync.events`, `sync.resume`, `report.list` and the evidence of `report.get` stop at their
//! byte budget, always with at least one item, and their continuation signal (`has_more`,
//! `next`, `evidence_next`) reaches every item. Every test sends the largest messages the
//! limits allow (`MESSAGE_JSON_MAX`), from a bot member, as embeds are for bots only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, mark_external_bot, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::command::object::{Embed, message_json_len};
use zaun_community_protocol::ids::ChannelId;
use zaun_community_protocol::limits::{MAX_COMMAND, MESSAGE_JSON_MAX};

/// The largest content and embeds a `message.send` envelope (≤ `MAX_COMMAND`) carries.
const TARGET: usize = MAX_COMMAND - 512;
const _: () = assert!(TARGET <= MESSAGE_JSON_MAX);

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        ..EngineConfig::default()
    })
}

/// A community with `n` members, the first of them a bot, which sends the large messages.
fn with_bot(net: &mut Net, name: &str, n: usize) -> Fixture {
    let f = community(net, name, n);
    mark_external_bot(net, f.genesis.community_id, f.members[0].member.unwrap());
    f
}

/// A `message.send` body whose content and embeds come within 400 bytes of `TARGET`, as much
/// as a command envelope carries: ten embeds with 6 000 scalars of text, mostly control
/// characters (6 JSON bytes each), and links long enough to fill the rest.
fn largest_send(content: &str) -> Value {
    let body = |described: usize, link: usize| {
        let mut embed = json!({
            "title": "\u{1}".repeat(256),
            "url": format!("https://example.org/{}", "a".repeat(link)),
            "author": {"name": "a", "url": format!("https://example.org/{}", "b".repeat(link))},
        });
        if described > 0 {
            embed["description"] = json!("\u{1}".repeat(described));
        }
        json!({"content": content, "embeds": vec![embed; 10]})
    };
    let len = |b: &Value| {
        let embeds: Vec<Embed> = serde_json::from_value(b["embeds"].clone()).unwrap();
        message_json_len(b["content"].as_str().unwrap(), &embeds)
    };
    let mut described = 343;
    while described > 0 && len(&body(described, 0)) > TARGET - 400 {
        described -= 1;
    }
    let link = ((TARGET - len(&body(described, 0))) / 20).min(2_000);
    let full = body(described, link);
    let n = len(&full);
    assert!(n <= TARGET && n > TARGET - 400, "{n}");
    full
}

/// Sends `n` of the largest messages (every third one small) as `who`; their ids in order.
fn send_large(net: &mut Net, who: &mut Client, ch: ChannelId, n: usize) -> Vec<Value> {
    let big = "\u{1}".repeat(4_000);
    let mut sent = Vec::new();
    for i in 0..n {
        let body = if i % 3 == 2 {
            json!({"content": format!("small {i}")})
        } else {
            largest_send(&big)
        };
        sent.push(ok(&who.call(net, "message.send", Some(ch), body))["message_id"].clone());
        net.advance(1_100);
    }
    sent
}

/// The message ids of the `message.created` envelopes among `events`, with their sequences.
fn created(events: &Value) -> Vec<(u64, Value)> {
    events
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "message.created")
        .map(|e| {
            (
                e["sequence"].as_u64().unwrap(),
                e["body"]["message_id"].clone(),
            )
        })
        .collect()
}

#[test]
fn history_pages_of_the_largest_messages_fit_a_frame_and_page_on() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Big", 1);
    let ch = f.general;
    let sent = send_large(&mut net, &mut f.members[0], ch, 8);
    let owner = &mut f.owner;

    // Newest first with `before`, then oldest first with `after`: every page fits a frame
    // (no INTERNAL), holds at least one message, and the cursor reaches every message.
    for ascending in [false, true] {
        let mut seen: Vec<(u64, Value)> = Vec::new();
        // `after: 0` starts from the oldest; no cursor starts from the newest.
        let mut cursor: Option<u64> = ascending.then_some(0);
        let mut pages = 0;
        loop {
            let mut body = json!({"limit": 100});
            if let Some(c) = cursor {
                body[if ascending { "after" } else { "before" }] = json!(c);
            }
            let page = ok(&owner.call(&mut net, "message.history", Some(ch), body));
            pages += 1;
            let messages = page["messages"].as_array().unwrap();
            assert!(!messages.is_empty(), "{page}");
            let seqs: Vec<u64> = messages
                .iter()
                .map(|m| m["sequence"].as_u64().unwrap())
                .collect();
            assert!(
                seqs.windows(2).all(|w| w[0] < w[1]),
                "ascending within a page"
            );
            for m in messages {
                seen.push((m["sequence"].as_u64().unwrap(), m["message_id"].clone()));
            }
            cursor = Some(if ascending {
                seqs[seqs.len() - 1]
            } else {
                seqs[0]
            });
            if page["has_more"] == false {
                break;
            }
            assert!(pages < 20, "no progress");
        }
        // At most two of the largest messages share a page, so the pages were cut by size.
        assert!(pages >= 3, "{pages} pages");
        seen.sort_by_key(|(s, _)| *s);
        let ids: Vec<Value> = seen.into_iter().map(|(_, id)| id).collect();
        assert_eq!(ids, sent, "ascending = {ascending}");
    }
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn an_edit_cannot_push_a_message_past_the_json_limit() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Edit", 1);
    let ch = f.general;
    let author = &mut f.members[0];
    let id = ok(&author.call(&mut net, "message.send", Some(ch), largest_send("x")))["message_id"]
        .clone();
    // The stored embeds take almost all of `MESSAGE_JSON_MAX`; a long content on top would
    // exceed it.
    let long = author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "\u{1}".repeat(4_000)}),
    );
    assert_eq!(code(&long), "PAYLOAD_TOO_LARGE");
    assert_eq!(long["error"]["limit"], MESSAGE_JSON_MAX);
    ok(&author.call(
        &mut net,
        "message.edit",
        Some(ch),
        json!({"message_id": id, "content": "short"}),
    ));
}

#[test]
fn sync_events_pages_are_cut_by_size_and_page_on() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Events", 1);
    let ch = f.general;
    let sent = send_large(&mut net, &mut f.members[0], ch, 8);
    let owner = &mut f.owner;
    let mut after = 0;
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        let body = json!({"stream": "channel", "channel_id": ch, "after": after, "limit": 200});
        let page = ok(&owner.call(&mut net, "sync.events", None, body));
        pages += 1;
        let events = page["events"].as_array().unwrap();
        assert!(!events.is_empty(), "{page}");
        after = events.last().unwrap()["sequence"].as_u64().unwrap();
        seen.extend(created(&page["events"]));
        if page["has_more"] == false {
            break;
        }
        assert!(pages < 20, "no progress");
    }
    assert!(pages >= 3, "{pages} pages");
    let ids: Vec<Value> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(ids, sent);
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn sync_resume_is_cut_by_size_and_continues() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Resume", 1);
    let a = f.general;
    let created = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"name": "second", "kind": {"t": "text"}}),
    ));
    let b: ChannelId = serde_json::from_value(created["channel_id"].clone()).unwrap();
    let sent_a = send_large(&mut net, &mut f.members[0], a, 5);
    let sent_b = send_large(&mut net, &mut f.members[0], b, 5);
    let owner = &mut f.owner;
    let (mut member_after, mut after) = (0, [0, 0]);
    let mut seen: [Vec<Value>; 2] = [Vec::new(), Vec::new()];
    let (mut rounds, mut starved) = (0, 0);
    loop {
        let body = json!({"member_after": member_after, "channels": [
            {"channel_id": a, "after": after[0]}, {"channel_id": b, "after": after[1]}]});
        let page = ok(&owner.call(&mut net, "sync.resume", None, body));
        rounds += 1;
        let member = &page["member"];
        if let Some(last) = member["events"].as_array().unwrap().last() {
            member_after = last["sequence"].as_u64().unwrap();
        }
        let mut more = member["has_more"] == true;
        for (i, channel) in page["channels"].as_array().unwrap().iter().enumerate() {
            let events = channel["events"].as_array().unwrap();
            if let Some(last) = events.last() {
                after[i] = last["sequence"].as_u64().unwrap();
            }
            // A stream the budget cut to nothing still says so.
            if events.is_empty() && channel["has_more"] == true {
                starved += 1;
            }
            more |= channel["has_more"] == true;
            seen[i].extend(created_ids(&channel["events"]));
        }
        if !more {
            break;
        }
        assert!(rounds < 30, "no progress");
    }
    assert!(starved >= 1, "no stream was cut to nothing");
    assert_eq!(seen[0], sent_a);
    assert_eq!(seen[1], sent_b);
    assert!(net.engine.take_diagnostics().is_empty());
}

fn created_ids(events: &Value) -> Vec<Value> {
    created(events).into_iter().map(|(_, id)| id).collect()
}

fn report(net: &mut Net, who: &mut Client, evidence: &[Value]) -> Value {
    let body = json!({"category": {"t": "spam"}, "description": "\u{1}".repeat(2_000),
        "target": {"t": "message", "c": evidence[0]}, "evidence_message_ids": evidence});
    ok(&who.call(net, "report.create", None, body))["report_id"].clone()
}

#[test]
fn report_get_pages_twenty_large_snapshots() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Evidence", 1);
    let ch = f.general;
    let big = "\u{1}".repeat(4_000);
    let mut evidence = Vec::new();
    for _ in 0..20 {
        let body = largest_send(&big);
        let id =
            ok(&f.members[0].call(&mut net, "message.send", Some(ch), body))["message_id"].clone();
        evidence.push(id);
        net.advance(1_100);
    }
    // The 20 large messages filled the moderator's in-flight window, which stalls live
    // delivery until a new session (§10.5); start one, so the report goes out live.
    f.owner.hello(&mut net, None);
    let rid = report(&mut net, &mut f.owner, &evidence);
    f.owner.pull(&mut net);
    let live = f.owner.events_of("report.created").pop();
    let live = live.expect("report.created never arrived live");
    assert_eq!(live["body"]["evidence_next"], 1);
    // The announcement to the moderator, journaled in its member stream, carries the first
    // snapshot only.
    let mut after = 0;
    let announced = loop {
        let body = json!({"stream": "member", "after": after, "limit": 200});
        let page = ok(&f.owner.call(&mut net, "sync.events", None, body));
        let events = page["events"].as_array().unwrap();
        if let Some(e) = events.iter().find(|e| e["type"] == "report.created") {
            break e.clone();
        }
        assert_eq!(page["has_more"], true, "no report.created");
        after = events.last().unwrap()["sequence"].as_u64().unwrap();
    };
    assert_eq!(announced["body"]["evidence_next"], 1);
    assert_eq!(announced["body"]["evidence"][1]["omitted"], true);

    let mut from = 0;
    let mut got = vec![0; 20];
    let mut calls = 0;
    loop {
        let mut body = json!({"report_id": rid});
        if from > 0 {
            body["evidence_from"] = json!(from);
        }
        let r = ok(&f.owner.call(&mut net, "report.get", None, body));
        calls += 1;
        let items = r["evidence"].as_array().unwrap();
        assert_eq!(items.len(), 20);
        let mut shown = 0;
        for (i, item) in items.iter().enumerate() {
            if item.get("content_snapshot").is_some() {
                assert!(i >= from && item.get("omitted").is_none(), "{i}");
                assert_eq!(item["content_snapshot"], json!(big));
                assert_eq!(item["embeds_snapshot"].as_array().unwrap().len(), 10);
                got[i] += 1;
                shown += 1;
            } else {
                assert_eq!(item["omitted"], true, "{i}");
            }
        }
        assert!(shown >= 1);
        match r.get("evidence_next") {
            Some(next) => from = usize::try_from(next.as_u64().unwrap()).unwrap(),
            None => break,
        }
        assert!(calls < 40, "no progress");
    }
    // Each snapshot came exactly once; one ~49 KB snapshot per response.
    assert_eq!(got, vec![1; 20]);
    assert_eq!(calls, 20);
    let bad = f.owner.call(
        &mut net,
        "report.get",
        None,
        json!({"report_id": rid, "evidence_from": 20}),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn report_list_pages_are_cut_by_size() {
    let mut net = net();
    let mut f = with_bot(&mut net, "Reports", 4);
    let ch = f.general;
    let sent = send_large(&mut net, &mut f.members[0], ch, 2);
    let mut reports = Vec::new();
    for i in 1..4 {
        reports.push(report(&mut net, &mut f.members[i], &[sent[i % 2].clone()]));
        net.advance(1_100);
    }
    let mut after: Option<Value> = None;
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        let mut body = json!({"limit": 100});
        if let Some(a) = &after {
            body["after"] = a.clone();
        }
        let page = ok(&f.owner.call(&mut net, "report.list", None, body));
        pages += 1;
        let listed = page["reports"].as_array().unwrap();
        assert!(!listed.is_empty(), "{page}");
        seen.extend(listed.iter().map(|r| r["report_id"].clone()));
        match page.get("next") {
            Some(next) => after = Some(next.clone()),
            None => break,
        }
        assert!(pages < 10, "no progress");
    }
    assert!(pages >= 2, "{pages} pages");
    assert_eq!(seen, reports);
    assert!(net.engine.take_diagnostics().is_empty());
}
