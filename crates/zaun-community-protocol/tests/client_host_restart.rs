//! A host that lost the session (it restarted): `HELLO_REQUIRED` on the session's own ack, or
//! sent unasked, makes the session say hello again and catch up (§6.2, §6.3, §10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::{ACK_LINGER_MS, ClientEvent, REHELLO_SPREAD_MS, Session};
use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, ResponseEnvelope};
use zaun_community_protocol::ids::{CommunityId, RequestId};

/// Feeds 16 member events, so an ack goes out; returns it.
fn an_ack(host: &mut FakeHost, s: &mut Session, c: CommunityId) -> CommandEnvelope {
    for seq in 1..=16 {
        feed(s, whole(&member_event(c, seq)), NOW);
    }
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    let sent = host.take(s);
    sent.into_iter().find(|e| e.kind == "sync.ack").unwrap()
}

fn kinds(host: &mut FakeHost, s: &mut Session) -> Vec<String> {
    host.take(s).into_iter().map(|e| e.kind).collect()
}

fn unasked(error: ErrorBody) -> Vec<String> {
    whole(&serde_json::to_value(ResponseEnvelope::error(None, error)).unwrap())
}

#[test]
fn an_ack_refused_with_hello_required_says_hello_and_resumes() {
    let (mut host, mut s, c) = bound_setup();
    let ack = an_ack(&mut host, &mut s, c);
    let t = NOW + 1_000;
    feed(
        &mut s,
        host.err(ack.request_id.unwrap(), ErrorBody::hello_required()),
        t,
    );
    assert_eq!(kinds(&mut host, &mut s), ["session.hello", "sync.resume"]);
}

#[test]
fn an_unasked_hello_required_says_hello_within_the_spread() {
    let (mut host, mut s, _) = bound_setup();
    let events = feed(&mut s, unasked(ErrorBody::hello_required()), NOW);
    assert!(events.is_empty(), "handled, not reported: {events:?}");
    let mut said = None;
    let mut said_id = None;
    for t in (NOW..=NOW + REHELLO_SPREAD_MS).step_by(100) {
        s.poll_timeouts(t);
        let sent = host.take(&mut s);
        if !sent.is_empty() {
            let k: Vec<&str> = sent.iter().map(|e| e.kind.as_str()).collect();
            assert_eq!(k, ["session.hello", "sync.resume"]);
            said = Some(t);
            said_id = sent[0].request_id;
            break;
        }
    }
    assert!(said.is_some(), "no hello within the spread");
    // Once, however many nudges come while that hello waits for its welcome: only it is
    // resent (same request id), no new hello is said.
    feed(
        &mut s,
        unasked(ErrorBody::hello_required()),
        NOW + REHELLO_SPREAD_MS,
    );
    s.poll_timeouts(NOW + 3 * REHELLO_SPREAD_MS);
    assert!(new_hellos(&mut host, &mut s, said_id).is_empty());
}

/// Hellos sent other than (resends of) `id`.
fn new_hellos(host: &mut FakeHost, s: &mut Session, id: Option<RequestId>) -> Vec<RequestId> {
    host.take(s)
        .into_iter()
        .filter(|e| e.kind == "session.hello" && e.request_id != id)
        .filter_map(|e| e.request_id)
        .collect()
}

#[test]
fn a_nudge_before_the_welcome_changes_nothing() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0).request_id;
    feed(&mut s, unasked(ErrorBody::hello_required()), NOW);
    s.poll_timeouts(NOW + 2 * REHELLO_SPREAD_MS);
    assert!(new_hellos(&mut host, &mut s, hello).is_empty());
}

#[test]
fn a_busy_or_internal_ack_is_retried_like_a_rate_limited_one() {
    for error in [ErrorBody::busy(3_000), ErrorBody::internal()] {
        let (mut host, mut s, c) = bound_setup();
        let ack = an_ack(&mut host, &mut s, c);
        let t = NOW + 1_000;
        let events = feed(&mut s, host.err(ack.request_id.unwrap(), error.clone()), t);
        let [ClientEvent::Retrying { retry_at_ms, .. }] = events[..] else {
            panic!("{events:?}")
        };
        assert!(retry_at_ms >= t + 2_000, "{retry_at_ms}");
        s.poll_timeouts(retry_at_ms - 1);
        assert!(kinds(&mut host, &mut s).is_empty());
        s.poll_timeouts(retry_at_ms);
        assert_eq!(kinds(&mut host, &mut s), ["sync.ack"], "{error:?}");
    }
}
