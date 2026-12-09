//! `sync.resume` and `sync.snapshot` paging (specification §10.1, §10.3, §12): a new channel
//! the member cannot read history in is reported at its head; the events go in stream order
//! while they fit, and every stream cut short says so.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Net, community, ok};
use zaun_community_protocol::limits::PAGE_BYTES;

fn deny_history(net: &mut Net, f: &mut support::Fixture) {
    let deny = zaun_community_protocol::bits::Permissions::READ_MESSAGE_HISTORY
        .bits()
        .to_string();
    ok(&f.owner.call(
        net,
        "channel.permissions.update",
        Some(f.general),
        json!({ "set": [{ "target": { "t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA" },
                          "allow": "0", "deny": deny }], "remove": [] }),
    ));
}

#[test]
fn a_new_channel_without_read_history_starts_at_its_head() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Head", 1);
    for i in 0..3 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(f.general),
            json!({"content": format!("m{i}")}),
        ));
    }
    deny_history(&mut net, &mut f);
    let r = ok(&f.members[0].call(
        &mut net,
        "sync.resume",
        None,
        json!({"member_after": 0, "channels": []}),
    ));
    let new: Vec<&Value> = r["new"].as_array().unwrap().iter().collect();
    let general = new
        .iter()
        .find(|n| n["channel_id"] == json!(f.general))
        .unwrap();
    assert_eq!(general["floor"], general["head_seq"], "{r}");
}

#[test]
fn a_full_resume_stops_at_the_budget_and_flags_every_stream_left() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Full", 1);
    let mut channels = vec![f.general];
    for i in 0..3 {
        let ch = ok(&f.owner.call(
            &mut net,
            "channel.create",
            None,
            json!({"kind": {"t": "text"}, "name": format!("c{i}")}),
        ));
        channels.push(serde_json::from_value(ch["channel_id"].clone()).unwrap());
    }
    let big = "x".repeat(3_900);
    for ch in &channels {
        for _ in 0..12 {
            net.advance(1_000);
            ok(&f
                .owner
                .call(&mut net, "message.send", Some(*ch), json!({"content": big})));
        }
    }
    let listed: Vec<Value> = channels
        .iter()
        .map(|c| json!({"channel_id": c, "after": 0}))
        .collect();
    let r = ok(&f.members[0].call(
        &mut net,
        "sync.resume",
        None,
        json!({"member_after": 0, "channels": listed}),
    ));
    assert!(r.to_string().len() <= PAGE_BYTES, "{}", r.to_string().len());
    let streams = r["channels"].as_array().unwrap();
    assert_eq!(streams.len(), 4);
    // 48 events of ~4 KB do not fit 124 KiB: the first channels fill it, the rest are cut, and
    // every channel still holding events says so.
    let counts: Vec<usize> = streams
        .iter()
        .map(|s| s["events"].as_array().unwrap().len())
        .collect();
    assert!(counts.iter().sum::<usize>() < 48, "{counts:?}");
    assert_eq!(*counts.last().unwrap(), 0, "{counts:?}");
    for s in streams {
        let n = s["events"].as_array().unwrap().len();
        assert_eq!(s["has_more"], n < 12, "{counts:?}");
    }
}

#[test]
fn snapshot_pages_by_id_and_says_when_more_follow() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Snap", 0);
    for i in 0..4 {
        ok(&f.owner.call(
            &mut net,
            "channel.create",
            None,
            json!({"kind": {"t": "text"}, "name": format!("c{i}")}),
        ));
    }
    let mut seen = Vec::new();
    let mut after: Option<Value> = None;
    loop {
        let mut body = json!({"part": "channels", "limit": 2});
        if let Some(a) = &after {
            body["after"] = a.clone();
        }
        let page = ok(&f.owner.call(&mut net, "sync.snapshot", None, body));
        let items = page["items"].as_array().unwrap();
        assert!(items.len() <= 2);
        seen.extend(items.iter().map(|i| i["channel_id"].clone()));
        match page.get("next") {
            Some(n) if !n.is_null() => after = Some(n.clone()),
            _ => break,
        }
    }
    assert_eq!(seen.len(), 5, "{seen:?}");
    let mut sorted = seen.clone();
    sorted.sort_by_key(|v| v.as_str().unwrap().to_owned());
    sorted.dedup();
    assert_eq!(sorted.len(), 5);
}
