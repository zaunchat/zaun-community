//! Scenario 7: fragmentation, the in-flight window, and stalls.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig};

fn net() -> Net {
    Net::with_config(EngineConfig {
        text_budget: 2_000,
        in_flight_window: 32,
        creation: CreationPolicy::Open,
        ..EngineConfig::default()
    })
}

#[test]
fn large_frames_are_fragmented_and_count_against_the_window() {
    let mut net = net();
    let mut f = community(&mut net, "Frames", 1);
    let general = Some(f.general);
    f.members[0].pull(&mut net);
    f.members[0].ack(&mut net);
    let big = "é".repeat(4_000); // 8 000 bytes of content
    let before = f.members[0].messages;
    ok(&f
        .owner
        .call(&mut net, "message.send", general, json!({ "content": big })));
    f.members[0].pull(&mut net);
    let fragments = f.members[0].messages - before;
    assert!(
        fragments >= 4,
        "an 8 KB event over a 2 KB budget is fragmented: {fragments}"
    );
    assert_eq!(
        f.members[0].events_of("message.created")[0]["body"]["content"],
        json!(big)
    );
    // Without acks, pushes stop once the window (32 messages, the ack response included)
    // cannot take the next frame.
    for _ in 0..10 {
        ok(&f
            .owner
            .call(&mut net, "message.send", general, json!({ "content": big })));
    }
    f.members[0].pull(&mut net);
    let received = f.members[0].messages - before;
    assert!(received <= 31, "window caps pushes: {received}");
    let got = f.members[0].events_of("message.created").len();
    assert!(got < 11, "some events wait: {got}");
    // An ack frees the window; waiting frames flow again.
    f.members[0].ack(&mut net);
    f.members[0].pull(&mut net);
    assert!(f.members[0].events_of("message.created").len() > got);
}

#[test]
fn a_stalled_member_gets_nothing_until_it_acks_then_repairs_the_gap() {
    let mut net = net();
    let mut f = community(&mut net, "Stall", 1);
    let general = Some(f.general);
    f.members[0].pull(&mut net);
    f.members[0].ack(&mut net); // window: 1 (the ack's response)
    let before = f.members[0].messages;
    for i in 0..31 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            general,
            json!({ "content": format!("small {i}") }),
        ));
    }
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].messages - before,
        31,
        "window now full: stalled"
    );
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "while stalled" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].messages - before,
        31,
        "nothing pushed while stalled"
    );
    f.members[0].ack(&mut net);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "after ack" }),
    ));
    f.members[0].pull(&mut net);
    let last = f.members[0].events.last().unwrap().clone();
    assert_eq!(last["body"]["content"], "after ack");
    assert_eq!(last["sequence"], 33);
    // The gap (sequence 32) is repaired from the cursor.
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": f.general, "after": 31, "limit": 10 }),
    ));
    let seqs: Vec<u64> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![32, 33]);
    // Fill the window again; this time a resync lifts the stall.
    f.members[0].ack(&mut net);
    for i in 0..31 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            general,
            json!({ "content": format!("again {i}") }),
        ));
    }
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "missed" }),
    ));
    f.members[0].pull(&mut net);
    assert!(
        !f.members[0]
            .events
            .iter()
            .any(|e| e["body"]["content"] == "missed")
    );
    let resumed = ok(&f.members[0].call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [{ "channel_id": f.general, "after": 64 }] }),
    ));
    assert_eq!(
        resumed["channels"][0]["events"][0]["body"]["content"],
        "missed"
    );
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "live again" }),
    ));
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].events.last().unwrap()["body"]["content"],
        "live again"
    );
}
