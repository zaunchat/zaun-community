//! The keep-alive and the ack cadence's count (§10.5): an idle session acks every 4 minutes
//! and resumes after more than 5 minutes of silence (before its next command when one goes
//! at the same moment); a `sync.resume_hint` makes it resume; fragments count one each
//! toward the next ack, and `signal.*` events not at all.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::json;
use zaun_community_protocol::client::{
    ACK_LINGER_MS, DEFAULT_TEXT_BUDGET, KEEP_ALIVE_MS, RESUME_AFTER_SILENCE_MS,
};

fn kinds(host: &mut FakeHost, s: &mut zaun_community_protocol::client::Session) -> Vec<String> {
    host.take(s).into_iter().map(|e| e.kind).collect()
}

/// The kinds sent, without the acks the welcome frame made due.
fn commands(host: &mut FakeHost, s: &mut zaun_community_protocol::client::Session) -> Vec<String> {
    let mut k = kinds(host, s);
    k.retain(|k| k != "sync.ack");
    k
}

#[test]
fn an_idle_session_acks_every_four_minutes() {
    let (mut host, mut s, _) = bound_setup();
    s.poll_timeouts(NOW + KEEP_ALIVE_MS - 1);
    assert!(kinds(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + KEEP_ALIVE_MS);
    assert_eq!(kinds(&mut host, &mut s), ["sync.ack"]);
    s.poll_timeouts(NOW + KEEP_ALIVE_MS + 1_000);
    assert!(kinds(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + 2 * KEEP_ALIVE_MS);
    assert_eq!(kinds(&mut host, &mut s), ["sync.ack"]);
}

#[test]
fn a_session_silent_past_five_minutes_resumes_before_its_next_command() {
    let (mut host, mut s, c) = bound_setup();
    // Suspended: no poll for six minutes, then a command right away.
    send_message(&mut s, c, NOW + RESUME_AFTER_SILENCE_MS + 60_000);
    assert_eq!(commands(&mut host, &mut s), ["sync.resume", "message.send"]);
}

#[test]
fn a_silent_session_resumes_at_its_next_poll() {
    let (mut host, mut s, _) = bound_setup();
    s.poll_timeouts(NOW + RESUME_AFTER_SILENCE_MS + 1);
    assert_eq!(commands(&mut host, &mut s), ["sync.resume"]);
}

#[test]
fn a_resume_hint_makes_the_session_resume() {
    let (mut host, mut s, c) = bound_setup();
    let hint = event_value(c, "live", None, None, "sync.resume_hint", json!({}));
    let events = feed(&mut s, whole(&hint), NOW + 10);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(kinds(&mut host, &mut s), ["sync.resume"]);
}

#[test]
fn a_hint_during_a_follow_up_page_is_not_forgotten() {
    let (mut host, mut s, c) = bound_setup();
    s.resume_request(NOW).unwrap();
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "member": { "events": [], "has_more": true } });
    feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW + 1);
    let follow = host.take(&mut s);
    let events = follow.iter().find(|e| e.kind == "sync.events").unwrap();
    let hint = event_value(c, "live", None, None, "sync.resume_hint", json!({}));
    feed(&mut s, whole(&hint), NOW + 2);
    assert!(commands(&mut host, &mut s).is_empty(), "waits for the page");
    let done = json!({ "events": [], "has_more": false });
    feed(&mut s, host.ok(events.request_id.unwrap(), &done), NOW + 3);
    assert_eq!(commands(&mut host, &mut s), ["sync.resume"]);
}

#[test]
fn every_fragment_counts_toward_the_next_ack() {
    let (mut host, mut s, c) = bound_setup();
    // One member event, cut into many small fragments: each is a message of the window.
    let mut big = member_event(c, 1);
    big["body"]["pad"] = json!("x".repeat(8_000));
    let messages = frame(&big.to_string(), 400);
    assert!(messages.len() >= 16, "{}", messages.len());
    feed(&mut s, messages, NOW);
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    assert_eq!(kinds(&mut host, &mut s), ["sync.ack"]);
}

#[test]
fn signals_count_on_their_own_and_make_an_ack_due_at_eight() {
    let (mut host, mut s, c) = bound_setup();
    let typing = event_value(
        c,
        "live",
        None,
        Some("AQEBAQEBAQEBAQEBAQEBAQ"),
        "signal.typing",
        json!({"channel_id": "AQEBAQEBAQEBAQEBAQEBAQ", "member_ids": []}),
    );
    // Sixteen frames (the welcome and 15 events) make an ack due; it resets both counts.
    for seq in 1..=15 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    assert_eq!(kinds(&mut host, &mut s), ["sync.ack"]);
    // Seven signal-only frames and ten frames: nothing is due yet.
    let t = NOW + 1_000;
    for _ in 0..7 {
        feed(&mut s, whole(&typing), t);
    }
    for seq in 16..=25 {
        feed(&mut s, whole(&member_event(c, seq)), t);
    }
    s.poll_timeouts(t + ACK_LINGER_MS);
    assert!(kinds(&mut host, &mut s).is_empty());
    // The host sends at most 8 signal-only messages without an ack (§10.5).
    feed(&mut s, whole(&typing), t);
    s.poll_timeouts(t + 2 * ACK_LINGER_MS);
    assert_eq!(kinds(&mut host, &mut s), ["sync.ack"]);
}

#[test]
fn the_default_budget_is_the_simplex_one() {
    assert_eq!(DEFAULT_TEXT_BUDGET, 13_124);
    const { assert!(ACK_LINGER_MS <= 100, "never held over the §5.4 interval") };
}
