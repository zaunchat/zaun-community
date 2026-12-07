//! Retries that cannot storm a host (§7.3): jittered backoff, no resends while the transport
//! is down, a few at a time after an outage, and `INTERNAL` taken as final once it repeats.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use std::collections::BTreeSet;

use fixture::*;
use zaun_community_protocol::client::{
    ClientEvent, INTERNAL_TRIES, RESEND_BURST, RESEND_REFILL_MS, RetryPolicy, Session,
};
use zaun_community_protocol::envelope::ErrorBody;

fn messages_sent(s: &mut Session) -> usize {
    s.drain_transmit()
        .iter()
        .filter(|t| t.contains("\"message.send\""))
        .count()
}

#[test]
fn each_wait_after_the_first_is_spread_between_the_initial_delay_and_its_backoff() {
    let p = RetryPolicy::SPEC;
    assert_eq!(p.next_at(0, 1, None), 5_000, "the first wait is not spread");
    for attempt in 2..=6 {
        let waits: BTreeSet<u64> = (0..200).map(|_| p.next_at(0, attempt, None)).collect();
        let top = p.delay(attempt);
        assert!(
            waits.iter().all(|w| (5_000..=top).contains(w)),
            "{attempt}: {waits:?}"
        );
        assert!(waits.len() > 20, "{attempt}: not spread: {waits:?}");
    }
    assert_eq!(RetryPolicy::EXACT.next_at(0, 3, None), 20_000);
}

#[test]
fn nothing_is_resent_while_the_transport_is_down_and_one_initial_delay_after() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_quiet_session(&mut host, &g);
    send_message(&mut s, g.community_id(), NOW);
    s.drain_transmit();
    s.set_transport(false, NOW + 1_000);
    for t in (NOW..NOW + 600_000).step_by(1_000) {
        s.poll_timeouts(t);
    }
    assert_eq!(
        messages_sent(&mut s),
        0,
        "queued copies would pile up in the relay queue"
    );
    let back = NOW + 600_000;
    s.set_transport(true, back);
    s.poll_timeouts(back + 4_999);
    assert_eq!(
        messages_sent(&mut s),
        0,
        "the first copy and its answer may be on the way"
    );
    s.poll_timeouts(back + 5_000);
    assert_eq!(messages_sent(&mut s), 1);
}

#[test]
fn after_a_long_sleep_resends_go_a_few_at_a_time() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_quiet_session(&mut host, &g);
    for _ in 0..20 {
        send_message(&mut s, g.community_id(), NOW);
    }
    s.drain_transmit();
    let wake = NOW + 8 * 3_600_000;
    s.poll_timeouts(wake);
    assert_eq!(messages_sent(&mut s), RESEND_BURST as usize);
    s.poll_timeouts(wake + RESEND_REFILL_MS);
    assert_eq!(messages_sent(&mut s), 1);
    let mut t = wake + RESEND_REFILL_MS;
    let mut total = RESEND_BURST as usize + 1;
    while total < 20 {
        t += RESEND_REFILL_MS;
        s.poll_timeouts(t);
        total += messages_sent(&mut s);
    }
    assert!(
        t - wake <= 6_000,
        "all 20 within a few seconds: {}",
        t - wake
    );
}

#[test]
fn an_internal_failure_that_repeats_is_final() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_quiet_session(&mut host, &g);
    let id = send_message(&mut s, g.community_id(), NOW);
    s.drain_transmit();
    let mut t = NOW;
    for _ in 1..INTERNAL_TRIES {
        t += 1_000;
        let e = feed(&mut s, host.err(id, ErrorBody::internal()), t);
        assert!(matches!(e[..], [ClientEvent::Retrying { .. }]), "{e:?}");
        t += 60_000;
        s.poll_timeouts(t);
        assert_eq!(messages_sent(&mut s), 1);
    }
    let e = feed(&mut s, host.err(id, ErrorBody::internal()), t + 1_000);
    assert!(
        matches!(&e[..], [ClientEvent::Response(r)] if r.result.is_err()),
        "{e:?}"
    );
    assert_eq!(s.pending_count(), 0);
}

#[test]
fn texts_held_back_keep_only_the_newest() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_quiet_session(&mut host, &g);
    let ids: Vec<_> = (0..5)
        .map(|_| send_message(&mut s, g.community_id(), NOW))
        .collect();
    assert_eq!(s.hold_transmit(2), 3);
    let kept = s.drain_transmit();
    assert_eq!(kept.len(), 2);
    assert!(
        kept[1].contains(&serde_json::to_string(&ids[4]).unwrap()),
        "the newest stays"
    );
    // What was dropped is still pending: the session sends it again.
    assert_eq!(s.pending_count(), 5);
}
