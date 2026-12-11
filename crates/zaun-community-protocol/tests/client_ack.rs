//! The ack cadence (§10.5), the retry of a refused ack (§10.5), and request chunking (§10.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::client_host as fixture;

use fixture::*;
use serde_json::json;
use zaun_community_protocol::client::{ACK_LINGER_MS, ACK_PROMPT, ClientEvent, Session};
use zaun_community_protocol::command::object::{ChannelCursor, Empty};
use zaun_community_protocol::command::{Command, sync};
use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::ids::{ChannelId, CommunityId, RequestId};

fn acks(host: &mut FakeHost, s: &mut Session) -> Vec<(CommandEnvelope, sync::Ack)> {
    host.take(s)
        .into_iter()
        .filter_map(
            |env| match Command::parse(&env.kind, env.body.get()).unwrap() {
                Command::SyncAck(ack) => Some((env, ack)),
                _ => None,
            },
        )
        .collect()
}

#[test]
fn ack_after_sixteen_frames() {
    let (mut host, mut s, c) = bound_setup();
    // The welcome response was frame 1: responses occupy the host's window too.
    for seq in 1..=14 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    assert!(acks(&mut host, &mut s).is_empty());
    feed(&mut s, whole(&member_event(c, 15)), NOW);
    // Due now, it waits a moment for a command to go with.
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.member, 15);
    // The next ack comes after sixteen more frames.
    let t = NOW + 1_000;
    for seq in 16..=30 {
        feed(&mut s, whole(&member_event(c, seq)), t);
    }
    assert!(acks(&mut host, &mut s).is_empty());
    feed(&mut s, whole(&member_event(c, 31)), t);
    s.poll_timeouts(t + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent[0].1.member, 31);
    assert_eq!(sent[0].0.community_id, Some(c));
    // The ack's own response is not a frame to ack.
    let id = sent[0].0.request_id.unwrap();
    assert!(feed(&mut s, host.ok(id, &Empty {}), t + ACK_LINGER_MS + 1).is_empty());
    s.poll_timeouts(NOW + 60_000);
    assert!(acks(&mut host, &mut s).is_empty());
}

#[test]
fn ack_fifteen_seconds_after_the_first_unacked_frame() {
    let (mut host, mut s, c) = bound_setup();
    // The welcome (frame 1, at NOW) starts the 15 s; later frames do not move it.
    feed(&mut s, whole(&member_event(c, 1)), NOW + 10_000);
    s.poll_timeouts(NOW + 14_999);
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + 15_000);
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + 15_000 + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.member, 1);
}

/// A lone live event (the host's voice probe, specification §8.12) is acked like any frame,
/// within 15 s: the host takes a stay's connection that never acks it as gone.
#[test]
fn a_lone_live_event_is_acked_within_fifteen_seconds() {
    let (mut host, mut s, c) = bound_setup();
    s.poll_timeouts(NOW + 60_000);
    assert!(acks(&mut host, &mut s).is_empty(), "nothing to ack");
    let t = NOW + 60_000;
    let body = json!({ "channel_id": "AQEBAQEBAQEBAQEBAQEBAQ", "participant": {
        "member_id": member_id(), "voice_session": "AgICAgICAgICAgICAgICAg", "self_mute": false,
        "self_deaf": false, "server_mute": false, "server_deaf": false, "can_speak": true } });
    let probe = event_value(c, "live", None, None, "voice.updated", body);
    let events = feed(&mut s, whole(&probe), t);
    assert!(matches!(events[..], [ClientEvent::Event(_)]), "{events:?}");
    s.poll_timeouts(t + 15_000 + ACK_LINGER_MS);
    assert_eq!(acks(&mut host, &mut s).len(), 1);
}

/// A due ack goes with the next command, in the same flush, instead of on its own before it.
#[test]
fn a_due_ack_rides_with_the_next_command() {
    let (mut host, mut s, c) = bound_setup();
    for seq in 1..=15 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    assert!(acks(&mut host, &mut s).is_empty());
    send_message(&mut s, c, NOW + 10);
    let sent = host.take(&mut s);
    let kinds: Vec<&str> = sent.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["message.send", "sync.ack"]);
    s.poll_timeouts(NOW + 10_000);
    assert!(acks(&mut host, &mut s).is_empty(), "acked once");
}

#[test]
fn resume_request_chunks_channels() {
    let (mut host, mut s, _) = bound_setup();
    for i in 0..650u16 {
        let mut bytes = [1u8; 16];
        bytes[..2].copy_from_slice(&i.to_be_bytes());
        s.cursors_mut().set_channel(ChannelId::from_bytes(bytes), 1);
    }
    assert_eq!(s.resume_request(NOW).unwrap().len(), 2);
    let sent = host.take(&mut s);
    let counts: Vec<usize> = sent
        .iter()
        .map(|e| match Command::parse(&e.kind, e.body.get()).unwrap() {
            Command::SyncResume(r) => r.channels.len(),
            _ => 0,
        })
        .collect();
    assert_eq!(counts, [500, 150]);
}

/// The member-scope `commands` refusal (the only one a bound member's ack can still get).
fn refused(host: &FakeHost, id: RequestId, retry_after_ms: u64) -> Vec<String> {
    let e = ErrorBody::rate_limited(
        retry_after_ms,
        RateScope::Member,
        Some(RateCategory::Commands),
    );
    host.err(id, e)
}

/// The `retry_at_ms` of the single `Retrying` event for `id`, a `sync.ack`.
fn ack_retry_at(events: &[ClientEvent], id: RequestId) -> u64 {
    let at: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            ClientEvent::Retrying {
                request_id,
                kind: "sync.ack",
                retry_at_ms,
                ..
            } if *request_id == id => Some(*retry_at_ms),
            _ => None,
        })
        .collect();
    assert_eq!(at.len(), 1, "{events:?}");
    at[0]
}

fn channel_event(c: CommunityId, channel: ChannelId, seq: u64) -> serde_json::Value {
    let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" });
    let ch = channel.to_b64();
    event_value(c, "channel", Some(seq), Some(&ch), "message.deleted", body)
}

#[test]
fn a_rate_limited_ack_is_resent_after_retry_after_with_the_latest_cursors() {
    let (mut host, mut s, c) = bound_setup();
    let ch = ChannelId::from_bytes([7; 16]);
    // Frames 2–16 (the welcome was 1): one channel event, then 14 member events.
    feed(&mut s, whole(&channel_event(c, ch, 1)), NOW);
    for seq in 1..=14 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent.len(), 1);
    let at_1 = ChannelCursor {
        channel_id: ch,
        seq: 1,
    };
    assert_eq!(
        (sent[0].1.member, &sent[0].1.channels[..]),
        (14, &[at_1][..])
    );
    let id = sent[0].0.request_id.unwrap();
    let events = feed(&mut s, refused(&host, id, 5_000), NOW + 10);
    assert_eq!(ack_retry_at(&events, id), NOW + 5_010);
    // The member cursor moves on meanwhile (one frame: no cadence ack is due).
    feed(&mut s, whole(&member_event(c, 15)), NOW + 20);
    s.poll_timeouts(NOW + 5_009);
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + 5_010);
    let retry = acks(&mut host, &mut s);
    assert_eq!(retry.len(), 1);
    // The latest member cursor, and the refused ack's channel again.
    assert_eq!(retry[0].1.member, 15);
    assert_eq!(retry[0].1.channels, [at_1]);
    assert_ne!(retry[0].0.request_id, Some(id));
    // Accepted: nothing more is due.
    let retry_id = retry[0].0.request_id.unwrap();
    assert!(feed(&mut s, host.ok(retry_id, &Empty {}), NOW + 5_011).is_empty());
    s.poll_timeouts(NOW + 60_000);
    assert!(acks(&mut host, &mut s).is_empty());
}

#[test]
fn a_refused_ack_is_retried_without_new_frames_and_only_one_retry_is_pending() {
    let (mut host, mut s, c) = bound_setup();
    for seq in 1..=15 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    s.poll_timeouts(NOW + ACK_LINGER_MS);
    let first = acks(&mut host, &mut s)[0].0.request_id.unwrap();
    let events = feed(&mut s, refused(&host, first, 2_000), NOW);
    assert_eq!(ack_retry_at(&events, first), NOW + 2_000);
    // A stalled member receives nothing more; the retry still comes.
    s.poll_timeouts(NOW + 2_000);
    let second = acks(&mut host, &mut s);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].1.member, 15);
    let second = second[0].0.request_id.unwrap();
    let events = feed(&mut s, refused(&host, second, 3_000), NOW + 2_000);
    assert_eq!(ack_retry_at(&events, second), NOW + 5_000);
    // Sixteen more frames would make an ack due, but the pending retry holds it back.
    for seq in 16..=31 {
        feed(&mut s, whole(&member_event(c, seq)), NOW + 2_001);
    }
    s.poll_timeouts(NOW + 4_999);
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(NOW + 5_000);
    let third = acks(&mut host, &mut s);
    assert_eq!(third.len(), 1);
    assert_eq!(third[0].1.member, 31);
}

/// A fake host whose welcome lists `ack.prompt`, and a session bound on it whose clock
/// counts nothing yet: the welcome was acked 15 s after it came (a response starts no prompt
/// timer).
fn prompt_setup() -> (FakeHost, Session, CommunityId) {
    let g = make_genesis();
    let mut host = FakeHost::new();
    host.capabilities = vec!["frag".into(), ACK_PROMPT.into()];
    let mut s = bound_session(&mut host, &g);
    s.poll_timeouts(NOW + 15_000);
    s.poll_timeouts(NOW + 15_000 + ACK_LINGER_MS);
    assert_eq!(acks(&mut host, &mut s).len(), 1);
    (host, s, g.community_id())
}

const LATER: u64 = NOW + 60_000;

#[test]
fn the_hello_offers_the_prompt_ack_cadence() {
    let mut host = FakeHost::new();
    let mut s = session(None);
    s.hello(NOW).unwrap();
    let hello = hello_body(&host.take(&mut s)[0]);
    assert!(hello.capabilities.iter().any(|c| c == ACK_PROMPT));
}

/// With `ack.prompt` (§10.5) the host sends at most 8 messages past an ack: the client acks
/// every 4, so a live member never waits on it, and a member that went away leaves few stale
/// messages ahead of its next welcome.
#[test]
fn a_prompt_session_acks_every_four_messages() {
    let (mut host, mut s, c) = prompt_setup();
    for seq in 1..=3 {
        feed(&mut s, whole(&member_event(c, seq)), LATER);
    }
    s.poll_timeouts(LATER + ACK_LINGER_MS);
    assert!(acks(&mut host, &mut s).is_empty(), "three messages");
    feed(&mut s, whole(&member_event(c, 4)), LATER);
    s.poll_timeouts(LATER + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.member, 4);
}

#[test]
fn a_prompt_session_acks_two_seconds_after_an_event() {
    let (mut host, mut s, c) = prompt_setup();
    feed(&mut s, whole(&member_event(c, 1)), LATER);
    s.poll_timeouts(LATER + 1_999);
    assert!(acks(&mut host, &mut s).is_empty());
    s.poll_timeouts(LATER + 2_000);
    s.poll_timeouts(LATER + 2_000 + ACK_LINGER_MS);
    let sent = acks(&mut host, &mut s);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.member, 1);
}

/// A command tells the host the member is there: what it sent before is owed no prompt ack,
/// so a member that acts does not also ack (§10.5).
#[test]
fn a_prompt_session_that_sends_a_command_owes_no_ack_for_what_came_before() {
    let (mut host, mut s, c) = prompt_setup();
    for seq in 1..=3 {
        feed(&mut s, whole(&member_event(c, seq)), LATER);
    }
    send_message(&mut s, c, LATER);
    feed(&mut s, whole(&member_event(c, 4)), LATER + 10);
    s.poll_timeouts(LATER + 1_000);
    s.poll_timeouts(LATER + 1_000 + ACK_LINGER_MS);
    assert!(
        acks(&mut host, &mut s).is_empty(),
        "one message since the command"
    );
    s.poll_timeouts(LATER + 2_010);
    s.poll_timeouts(LATER + 2_010 + ACK_LINGER_MS);
    assert_eq!(
        acks(&mut host, &mut s).len(),
        1,
        "2 s after the event behind it"
    );
}

#[test]
fn a_welcome_without_the_capability_keeps_the_usual_cadence() {
    let (mut host, mut s, c) = bound_setup();
    for seq in 1..=5 {
        feed(&mut s, whole(&member_event(c, seq)), NOW);
    }
    s.poll_timeouts(NOW + 2_000 + ACK_LINGER_MS);
    assert!(acks(&mut host, &mut s).is_empty());
}
