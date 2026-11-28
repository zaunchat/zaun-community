//! Retries with backoff and byte-identical bodies (§6.3, §7.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::{ClientEvent, RetryPolicy};
use zaun_community_protocol::command::message;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::DAY_MS;

#[test]
fn policy_matches_the_specification() {
    let p = RetryPolicy::SPEC;
    let delays: Vec<u64> = (1..=8).map(|a| p.delay(a)).collect();
    assert_eq!(
        delays,
        [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000, 60_000]
    );
    assert_eq!(p.delay(200), 60_000);
    assert!(!p.expired(0, DAY_MS - 1));
    assert!(p.expired(0, DAY_MS));
}

#[test]
fn unanswered_command_is_resent_on_schedule_byte_identical() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    send_message(&mut s, g.community_id(), NOW);
    let original = s.drain_transmit();
    assert_eq!(original.len(), 1);
    let mut t = NOW;
    for delay in [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000] {
        assert!(s.poll_timeouts(t + delay - 1).is_empty());
        assert!(commands(&mut s).is_empty(), "resent before {delay} ms");
        s.poll_timeouts(t + delay);
        assert_eq!(commands(&mut s), original, "retry after {delay} ms");
        t += delay;
    }
}

#[test]
fn request_is_abandoned_after_a_day() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let id = send_message(&mut s, g.community_id(), NOW);
    s.drain_transmit();
    let events = s.poll_timeouts(NOW + DAY_MS);
    assert!(events
        .iter()
        .any(|e| matches!(e, ClientEvent::GaveUp { request_id, kind: "message.send" } if *request_id == id)));
    assert_eq!(s.pending_count(), 0);
    s.drain_transmit();
    assert!(s.poll_timeouts(NOW + DAY_MS + 120_000).is_empty());
    assert!(commands(&mut s).is_empty());
}

#[test]
fn terminal_response_stops_retries() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let id = send_message(&mut s, g.community_id(), NOW);
    s.drain_transmit();
    let events = feed(
        &mut s,
        host.err(id, ErrorBody::forbidden(None, None)),
        NOW + 100,
    );
    assert!(matches!(&events[..], [ClientEvent::Response(r)] if r.result.is_err()));
    s.poll_timeouts(NOW + 3_600_000);
    assert!(
        s.drain_transmit()
            .iter()
            .all(|t| !t.contains("message.send"))
    );
    assert_eq!(s.pending_count(), 0);
    // A late duplicate of the response is dropped silently.
    assert!(
        feed(
            &mut s,
            host.err(id, ErrorBody::forbidden(None, None)),
            NOW + 200
        )
        .is_empty()
    );
}

#[test]
fn transient_errors_retry_with_the_same_request() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let id = send_message(&mut s, g.community_id(), NOW);
    let original = s.drain_transmit();
    let events = feed(
        &mut s,
        host.err(id, ErrorBody::slowmode_active(3_500)),
        NOW + 100,
    );
    let [
        ClientEvent::Retrying {
            request_id,
            retry_at_ms,
            ..
        },
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!((*request_id, *retry_at_ms), (id, NOW + 100 + 3_500));
    s.poll_timeouts(NOW + 3_599);
    assert!(commands(&mut s).is_empty());
    s.poll_timeouts(NOW + 3_600);
    assert_eq!(commands(&mut s), original);
    // BUSY and INTERNAL retry too; then success ends it.
    feed(&mut s, host.err(id, ErrorBody::busy(10)), NOW + 3_700);
    feed(&mut s, host.err(id, ErrorBody::internal()), NOW + 3_800);
    assert_eq!(s.pending_count(), 1);
    let events = feed(&mut s, host.ok(id, &serde_json::json!({"message_id": "AQEBAQEBAQEBAQEBAQEBAQ", "sequence": 1, "timestamp": NOW})), NOW + 3_900);
    let [ClientEvent::Response(r)] = &events[..] else {
        panic!("{events:?}")
    };
    let sent = r.decode::<message::Send>().unwrap();
    assert_eq!(sent.sequence, 1);
    assert_eq!(s.pending_count(), 0);
}
