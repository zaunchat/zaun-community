//! Scenario 7: fragmentation, the in-flight window, and stalls.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::ids::RequestId;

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
    // Without acks, pushes stop once the window (32 messages) cannot take the next frame.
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
    f.members[0].ack(&mut net); // window: 0 (a successful ack is not answered)
    let before = f.members[0].messages;
    for i in 0..32 {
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
        32,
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
        32,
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
    assert_eq!(last["sequence"], 34);
    // The gap (sequence 33) is repaired from the cursor.
    let page = ok(&f.members[0].call(
        &mut net,
        "sync.events",
        None,
        json!({ "stream": "channel", "channel_id": f.general, "after": 32, "limit": 10 }),
    ));
    let seqs: Vec<u64> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![33, 34]);
    // Fill the window again; this time a resync lifts the stall.
    f.members[0].ack(&mut net);
    for i in 0..32 {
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
        json!({ "member_after": 0, "channels": [{ "channel_id": f.general, "after": 66 }] }),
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

/// A successful `sync.ack` is not answered (§10.5); a refused one is.
#[test]
fn a_successful_ack_gets_no_answer_and_a_refused_one_does() {
    let mut net = net();
    let mut f = community(&mut net, "Quiet", 1);
    let m = &mut f.members[0];
    m.pull(&mut net);
    let before = m.messages;
    let rid = RequestId::random().unwrap();
    let body = json!({ "member": 0, "channels": [] });
    let text = m.envelope("sync.ack", rid, m.community, None, &body);
    m.send_text(&mut net, &text);
    assert!(m.take_response(rid).is_none());
    assert_eq!(m.messages, before, "nothing sent back");
    // A malformed ack (a channel twice) is refused, with an answer.
    let rid = RequestId::random().unwrap();
    let body = json!({ "member": 0, "channels": [
        { "channel_id": f.general, "seq": 0 }, { "channel_id": f.general, "seq": 0 }
    ] });
    let text = m.envelope("sync.ack", rid, m.community, None, &body);
    m.send_text(&mut net, &text);
    let refused = m.take_response(rid).expect("an answer to a refused ack");
    assert_eq!(refused["ok"], false);
}
