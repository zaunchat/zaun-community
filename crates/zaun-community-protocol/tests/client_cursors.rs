//! Cursor ordering, dedup, batches and dropped events (§1.1, §9.4, §10, §10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::json;
use zaun_community_protocol::client::{ClientEvent, ProtocolError};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::CommunityId;

#[test]
fn events_apply_in_order_and_duplicates_drop() {
    let (_, mut s, c) = bound_setup();
    let e = feed(&mut s, whole(&member_event(c, 1)), NOW);
    let [ClientEvent::Event(r)] = &e[..] else {
        panic!("{e:?}")
    };
    assert!(matches!(r.event, Event::RoleDeleted(_)));
    assert!(feed(&mut s, whole(&member_event(c, 1)), NOW).is_empty());
    assert_eq!(s.cursors().member(), 1);
}

#[test]
fn batches_are_flattened_in_order() {
    let (_, mut s, c) = bound_setup();
    let channel = "AwMDAwMDAwMDAwMDAwMDAw";
    let msg = |seq| {
        let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" });
        event_value(
            c,
            "channel",
            Some(seq),
            Some(channel),
            "message.deleted",
            body,
        )
    };
    let live = event_value(
        c,
        "live",
        None,
        None,
        "member.left",
        json!({ "member_id": "BgYGBgYGBgYGBgYGBgYGBg" }),
    );
    let unknown = event_value(c, "member", Some(2), None, "future.thing", json!({}));
    let batch = json!({ "v": 1, "type": "events", "community_id": c,
        "body": { "events": [member_event(c, 1), msg(1), live, unknown, msg(2)] } });
    let e = feed(&mut s, whole(&batch), NOW);
    let kinds: Vec<&str> = e
        .iter()
        .map(|e| match e {
            ClientEvent::Event(r) => r.event.name(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "role.deleted",
            "message.deleted",
            "member.left",
            "message.deleted"
        ]
    );
    // The unknown type advanced the member cursor (§9.4).
    assert_eq!(s.cursors().member(), 2);
}

#[test]
fn wrong_version_community_and_nested_batches_are_dropped() {
    let (_, mut s, c) = bound_setup();
    let mut v2 = member_event(c, 1);
    v2["v"] = json!(2);
    let e = feed(&mut s, whole(&v2), NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::WrongVersion(2))]
    ));
    let other = member_event(CommunityId::from_bytes([5; 32]), 1);
    let e = feed(&mut s, whole(&other), NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::WrongCommunity)]
    ));
    let inner = json!({ "v": 1, "type": "events", "community_id": c, "body": { "events": [] } });
    let batch =
        json!({ "v": 1, "type": "events", "community_id": c, "body": { "events": [inner] } });
    let e = feed(&mut s, whole(&batch), NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::BadBatch)]
    ));
    assert_eq!(s.cursors().member(), 0);
}
