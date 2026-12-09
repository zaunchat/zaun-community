//! Scenarios 4 and 5: catching up after being away; hidden channels never leak.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::ids::ChannelId;

#[test]
fn an_offline_member_catches_up_gaplessly_with_sync_resume() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Resume", 1);
    let general = f.general;
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "m1" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("message.created").len(), 1);
    // Away for six minutes: no longer active, so nothing is pushed (§10.5).
    net.advance(6 * 60_000);
    let before = f.members[0].events_of("message.created").len();
    for i in 2..=5 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(general),
            json!({ "content": format!("m{i}") }),
        ));
    }
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].events_of("message.created").len(),
        before,
        "inactive members get no pushes (only the stall's resume hint)"
    );
    // Reconnect: hello, then resume from the cursor it has.
    let m = &mut f.members[0];
    m.hello(&mut net, None);
    let resumed = ok(&m.call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [{ "channel_id": general, "after": 1 }] }),
    ));
    let events = resumed["channels"][0]["events"].as_array().unwrap();
    let seqs: Vec<u64> = events
        .iter()
        .map(|e| e["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![2, 3, 4, 5]);
    assert_eq!(events[3]["body"]["content"], "m5");
    assert_eq!(resumed["channels"][0]["has_more"], false);
    assert_eq!(resumed["floors"][0]["floor"], 0);
    // Live pushes resume after the hello.
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "m6" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events.last().unwrap()["sequence"], 6);
}

#[test]
fn content_of_a_hidden_channel_never_reaches_a_member() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 1);
    let staff = ok(&f.owner.call(&mut net, "channel.create", None, json!({
        "kind": { "t": "text" }, "name": "staff",
        "overrides": [{ "target": { "t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA" }, "allow": "0", "deny": "1" }]
    })));
    let staff: ChannelId = serde_json::from_value(staff["channel_id"].clone()).unwrap();
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(staff),
        json!({ "content": "secret plans" }),
    ));
    let m = &mut f.members[0];
    m.pull(&mut net);
    let leaked = |c: &support::Client| {
        c.events
            .iter()
            .any(|e| e.to_string().contains("secret plans") || e["channel_id"] == json!(staff))
    };
    assert!(!leaked(m), "pushed: {:?}", m.events);
    let resumed = ok(&m.call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [{ "channel_id": staff, "after": 0 }] }),
    ));
    assert_eq!(resumed["hidden"], json!([staff]));
    assert!(!resumed.to_string().contains("secret plans"));
    let ev = m.call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": staff, "after": 0, "limit": 50 }),
    );
    assert_eq!(code(&ev), "NOT_FOUND");
    let hist = m.call(
        &mut net,
        "message.history",
        Some(staff),
        json!({ "limit": 50 }),
    );
    assert_eq!(code(&hist), "NOT_FOUND");
    let snap = ok(&m.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels" }),
    ));
    assert_eq!(
        snap["items"].as_array().unwrap().len(),
        1,
        "only general: {snap}"
    );
    let send = m.call(
        &mut net,
        "message.send",
        Some(staff),
        json!({ "content": "let me in" }),
    );
    assert_eq!(code(&send), "NOT_FOUND");
    // The owner sees it.
    let owner_hist = ok(&f.owner.call(
        &mut net,
        "message.history",
        Some(staff),
        json!({ "limit": 50 }),
    ));
    assert_eq!(owner_hist["messages"][0]["content"], "secret plans");
}

#[test]
fn a_visible_channel_without_read_history_is_forbidden_not_hidden() {
    let mut net = Net::new();
    let mut f = community(&mut net, "NoHistory", 1);
    let general = f.general;
    let deny = zaun_community_protocol::bits::Permissions::READ_MESSAGE_HISTORY
        .bits()
        .to_string();
    ok(&f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(general),
        json!({ "set": [{ "target": { "t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA" },
                          "allow": "0", "deny": deny }], "remove": [] }),
    ));
    let m = &mut f.members[0];
    let hist = m.call(
        &mut net,
        "message.history",
        Some(general),
        json!({ "limit": 5 }),
    );
    assert_eq!(code(&hist), "FORBIDDEN");
    let ev = m.call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": general, "after": 0, "limit": 5 }),
    );
    assert_eq!(code(&ev), "FORBIDDEN");
}
