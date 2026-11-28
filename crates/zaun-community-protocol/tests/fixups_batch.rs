//! The `events` batch envelope (specification §10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::envelope::{BatchError, EVENTS_TYPE, EventEnvelope, EventsBatch};
use zaun_community_protocol::ids::CommunityId;

const C: &str = "Xb3vQ1uN2mR8sT0pW4yZ6AAAAAAAAAAAAAAAAAAAAAA";
const D: &str = "Yb3vQ1uN2mR8sT0pW4yZ6AAAAAAAAAAAAAAAAAAAAAA";
const CH: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn event(community: &str, seq: u64) -> Value {
    json!({"v": 1, "type": "message.deleted", "community_id": community, "channel_id": CH,
        "stream": "channel", "sequence": seq, "timestamp": 5, "actor_id": null,
        "body": {"message_id": CH}})
}

fn batch(events: &[Value]) -> String {
    json!({"v": 1, "type": "events", "community_id": C, "body": {"events": events}}).to_string()
}

fn community() -> CommunityId {
    serde_json::from_value(json!(C)).unwrap()
}

#[test]
fn parses_a_batch_in_order() {
    let b = EventsBatch::parse(&batch(&[event(C, 1), event(C, 2)])).unwrap();
    assert_eq!((b.v, b.community_id), (1, community()));
    let seqs: Vec<_> = b.events.iter().map(|e| e.sequence).collect();
    assert_eq!(seqs, [Some(1), Some(2)]);
    assert!(EventsBatch::parse(&batch(&[])).unwrap().events.is_empty());
}

#[test]
fn serializes_the_engine_wire_form() {
    let events: Vec<EventEnvelope> = [event(C, 1), event(C, 2)]
        .iter()
        .map(|e| serde_json::from_value(e.clone()).unwrap())
        .collect();
    let text = EventsBatch::new(community(), events).serialize().unwrap();
    // The exact head and tail `distrib/flush.rs` writes around the event JSON.
    let head =
        format!(r#"{{"v":1,"type":"{EVENTS_TYPE}","community_id":"{C}","body":{{"events":["#);
    assert!(text.starts_with(&head), "{text}");
    assert!(text.ends_with("]}}"), "{text}");
    let back = EventsBatch::parse(&text).unwrap();
    assert_eq!(back.serialize().unwrap(), text);
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value,
        serde_json::from_str::<Value>(&batch(&[event(C, 1), event(C, 2)])).unwrap()
    );
}

#[test]
fn elements_must_name_the_batch_community_and_version() {
    let err = EventsBatch::parse(&batch(&[event(C, 1), event(D, 2)]));
    assert_eq!(err.unwrap_err(), BatchError::Mismatch(1));
    let mut v2 = event(C, 1);
    v2["v"] = json!(2);
    assert_eq!(
        EventsBatch::parse(&batch(&[v2])).unwrap_err(),
        BatchError::Mismatch(0)
    );
}

#[test]
fn batches_do_not_nest() {
    let inner: Value = serde_json::from_str(&batch(&[event(C, 1)])).unwrap();
    assert_eq!(
        EventsBatch::parse(&batch(&[event(C, 1), inner])).unwrap_err(),
        BatchError::Nested(1)
    );
    // A nested batch shaped like an event is still refused, on parse and on serialize.
    let mut fake = event(C, 1);
    fake["type"] = json!("events");
    assert_eq!(
        EventsBatch::parse(&batch(&[fake.clone()])).unwrap_err(),
        BatchError::Nested(0)
    );
    let e: EventEnvelope = serde_json::from_value(fake).unwrap();
    assert_eq!(
        EventsBatch::new(community(), vec![e])
            .serialize()
            .unwrap_err(),
        BatchError::Nested(0)
    );
    let response = json!({"v": 1, "type": "response", "request_id": null, "ok": true, "body": {}});
    assert_eq!(
        EventsBatch::parse(&batch(&[response])).unwrap_err(),
        BatchError::Nested(0)
    );
}

#[test]
fn invalid_elements_and_envelopes_are_refused() {
    let mut live = event(C, 1);
    live["stream"] = json!("live");
    assert_eq!(
        EventsBatch::parse(&batch(&[event(C, 1), live])).unwrap_err(),
        BatchError::Element(1)
    );
    for text in [
        "not json".to_owned(),
        "[]".to_owned(),
        event(C, 1).to_string(),
        json!({"v": 1, "type": "events", "community_id": C}).to_string(),
        json!({"v": 1, "type": "events", "community_id": C, "body": [[]]}).to_string(),
        format!("{} x", batch(&[])),
    ] {
        assert_eq!(
            EventsBatch::parse(&text).unwrap_err(),
            BatchError::Malformed,
            "{text}"
        );
    }
}
