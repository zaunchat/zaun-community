//! Gap repair through `sync.resume` (§10, §10.3, §10.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::{Value, json};
use zaun_community_protocol::client::{ClientEvent, Gap};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::ids::CommunityId;

const CHANNEL: &str = "AwMDAwMDAwMDAwMDAwMDAw";

fn msg(c: CommunityId, seq: u64) -> Value {
    let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" });
    event_value(
        c,
        "channel",
        Some(seq),
        Some(CHANNEL),
        "message.deleted",
        body,
    )
}

fn resync_member(events: &[ClientEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            ClientEvent::ResyncRequired {
                stream: Stream::Member,
                ..
            }
        )
    })
}

#[test]
fn gap_sends_resume_and_the_page_fills_it() {
    let (mut host, mut s, c) = bound_setup();
    feed(&mut s, whole(&member_event(c, 1)), NOW);
    let e = feed(&mut s, whole(&member_event(c, 3)), NOW);
    let gap = Gap {
        stream: Stream::Member,
        channel_id: None,
        expected: 2,
        received: 3,
    };
    assert!(matches!(e[..], [ClientEvent::Gap(g)] if g == gap), "{e:?}");
    assert_eq!(s.cursors().member(), 1);
    let resume = host.take(&mut s).remove(0);
    let Command::SyncResume(body) = Command::parse(&resume.kind, resume.body.get()).unwrap() else {
        panic!("{}", resume.kind)
    };
    assert_eq!(body.member_after, 1);
    // Another gap while the resume is in flight sends nothing new.
    feed(&mut s, whole(&member_event(c, 5)), NOW);
    assert!(host.take(&mut s).iter().all(|e| e.kind != "sync.resume"));
    let page = json!({ "member": { "events": [member_event(c, 2), member_event(c, 4)], "has_more": false } });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW + 10);
    assert_eq!(sequences(&e), [2, 3, 4, 5], "{e:?}");
    assert!(
        e.iter()
            .any(|e| matches!(e, ClientEvent::Response(r) if r.kind == "sync.resume"))
    );
    assert_eq!(s.cursors().member(), 5);
}

#[test]
fn unfillable_member_gap_requires_resync() {
    let (mut host, mut s, c) = bound_setup();
    feed(&mut s, whole(&member_event(c, 4)), NOW);
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "member": { "events": [], "has_more": false } });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert!(sequences(&e).is_empty());
    assert!(resync_member(&e), "{e:?}");
    // After a snapshot the caller resets the cursor and live events apply again.
    s.cursors_mut().set_member(10);
    assert_eq!(
        sequences(&feed(&mut s, whole(&member_event(c, 11)), NOW)),
        [11]
    );
}

#[test]
fn unfillable_channel_gap_is_skipped() {
    let (mut host, mut s, c) = bound_setup();
    feed(&mut s, whole(&msg(c, 1)), NOW);
    feed(&mut s, whole(&msg(c, 4)), NOW);
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "member": { "events": [], "has_more": false },
        "channels": [{ "channel_id": CHANNEL, "events": [], "has_more": false }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [4]);
    assert!(!resync_member(&e));
}

#[test]
fn resume_with_more_continues_and_floors_raise_cursors() {
    let (mut host, mut s, c) = bound_setup();
    // First event on an unknown channel is above 1: a gap (the cursor starts at 0).
    let e = feed(&mut s, whole(&msg(c, 12)), NOW);
    assert!(matches!(e[..], [ClientEvent::Gap(_)]));
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "member": { "events": [], "has_more": true },
        "floors": [{ "channel_id": CHANNEL, "floor": 11 }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [12]);
    // has_more: the member stream continues with `sync.events` from its cursor (§10.3).
    let next = host.take(&mut s);
    let follow = next.iter().find(|e| e.kind == "sync.events").unwrap();
    let Command::SyncEvents(r) = Command::parse(&follow.kind, follow.body.get()).unwrap() else {
        panic!()
    };
    assert_eq!((r.stream, r.channel_id, r.after), (Stream::Member, None, 0));
    assert!(next.iter().all(|e| e.kind != "sync.resume"));
}

#[test]
fn resync_required_is_reported() {
    let (mut host, mut s, c) = bound_setup();
    feed(&mut s, whole(&member_event(c, 4)), NOW);
    let resume = host.take(&mut s).remove(0);
    let page = json!({ "resync": [{ "stream": "member" }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert!(resync_member(&e));
    assert_eq!(s.cursors().member(), 0);
}

#[test]
fn split_resume_skips_only_the_channels_each_request_named() {
    let (mut host, mut s, c) = bound_setup();
    let channel = |i: u16| {
        let mut bytes = [9u8; 16];
        bytes[..2].copy_from_slice(&i.to_be_bytes());
        zaun_community_protocol::ids::ChannelId::from_bytes(bytes)
    };
    for i in 0..650u16 {
        s.cursors_mut().set_channel(channel(i), 1);
    }
    // A gap in the channel listed last (in the second request).
    let last = channel(649).to_b64();
    let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" });
    let ev = event_value(c, "channel", Some(3), Some(&last), "message.deleted", body);
    feed(&mut s, whole(&ev), NOW);
    let sent = host.take(&mut s);
    let resumes: Vec<_> = sent.iter().filter(|e| e.kind == "sync.resume").collect();
    assert_eq!(resumes.len(), 2);
    // The first response (not naming that channel) must not skip its gap.
    let empty = json!({ "member": { "events": [], "has_more": false } });
    let e = feed(&mut s, host.ok(resumes[0].request_id.unwrap(), &empty), NOW);
    assert!(sequences(&e).is_empty());
    let filled = json!({ "channels": [{ "channel_id": last, "has_more": false, "events": [
        event_value(c, "channel", Some(2), Some(&last), "message.deleted", json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ" }))
    ] }] });
    let e = feed(
        &mut s,
        host.ok(resumes[1].request_id.unwrap(), &filled),
        NOW,
    );
    assert_eq!(sequences(&e), [2, 3]);
}

#[test]
fn a_resume_cut_short_by_size_continues_instead_of_skipping_the_gap() {
    let (mut host, mut s, c) = bound_setup();
    // Sequences 1–11 are missing on the channel.
    feed(&mut s, whole(&msg(c, 12)), NOW);
    let resume = host.take(&mut s).remove(0);
    // The host's byte budget cut the channel after sequence 3: `has_more` with fewer events
    // than the 50 a stream may carry.
    let first: Vec<Value> = (1..=3).map(|q| msg(c, q)).collect();
    let page = json!({ "member": { "events": [], "has_more": false },
        "channels": [{ "channel_id": CHANNEL, "events": first, "has_more": true }],
        "floors": [{ "channel_id": CHANNEL, "floor": 0 }] });
    let e = feed(&mut s, host.ok(resume.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [1, 2, 3], "the gap is not skipped");
    // The channel continues with `sync.events` from sequence 3.
    let next = host.take(&mut s);
    let follow = next.iter().find(|e| e.kind == "sync.events").unwrap();
    let Command::SyncEvents(r) = Command::parse(&follow.kind, follow.body.get()).unwrap() else {
        panic!()
    };
    assert_eq!((r.stream, r.after), (Stream::Channel, 3));
    assert_eq!(json!(r.channel_id), json!(CHANNEL));
    // That page too is cut short: it continues again, from 7.
    let some: Vec<Value> = (4..=7).map(|q| msg(c, q)).collect();
    let page = json!({ "events": some, "has_more": true, "floor": 0 });
    let e = feed(&mut s, host.ok(follow.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), [4, 5, 6, 7]);
    let next = host.take(&mut s);
    let follow = next.iter().find(|e| e.kind == "sync.events").unwrap();
    let Command::SyncEvents(r) = Command::parse(&follow.kind, follow.body.get()).unwrap() else {
        panic!()
    };
    assert_eq!(r.after, 7);
    let rest: Vec<Value> = (8..=11).map(|q| msg(c, q)).collect();
    let page = json!({ "events": rest, "has_more": false, "floor": 0 });
    let e = feed(&mut s, host.ok(follow.request_id.unwrap(), &page), NOW);
    assert_eq!(sequences(&e), (8..=12).collect::<Vec<_>>());
    assert!(host.take(&mut s).iter().all(|e| e.kind != "sync.events"));
}
