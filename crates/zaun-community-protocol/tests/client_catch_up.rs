//! Catching up behind every hello of a bound session, the viewed channel first (§6.3, §10.3,
//! §10.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::{Value, json};
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::command::sync::{Events, Resume};
use zaun_community_protocol::envelope::CommandEnvelope;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

fn ch(n: u8) -> ChannelId {
    ChannelId::from_bytes([n; 16])
}

fn resume_of(env: &CommandEnvelope) -> Resume {
    match Command::parse(&env.kind, env.body.get()).unwrap() {
        Command::SyncResume(r) => r,
        other => panic!("not a resume: {other:?}"),
    }
}

fn events_of(env: &CommandEnvelope) -> Events {
    match Command::parse(&env.kind, env.body.get()).unwrap() {
        Command::SyncEvents(r) => r,
        other => panic!("not sync.events: {other:?}"),
    }
}

fn kinds(sent: &[CommandEnvelope]) -> Vec<&str> {
    sent.iter().map(|e| e.kind.as_str()).collect()
}

fn page_more(channels: &[ChannelId]) -> Value {
    let channels: Vec<Value> = channels
        .iter()
        .map(|c| json!({ "channel_id": c, "events": [], "has_more": true }))
        .collect();
    json!({ "member": { "events": [], "has_more": false }, "channels": channels })
}

/// Reconnects `s`: a new hello and its welcome; returns what went out behind the hello.
fn reconnect(
    host: &mut FakeHost,
    s: &mut zaun_community_protocol::client::Session,
    g: &zaun_community_protocol::client::owner::Genesis,
) -> Vec<CommandEnvelope> {
    s.hello(NOW + 1_000).unwrap();
    let sent = host.take(s);
    let binding = s.binding();
    feed(
        s,
        host.welcome(&sent[0], Some(g), binding, None),
        NOW + 1_100,
    );
    sent
}

#[test]
fn a_bound_session_resumes_right_behind_every_hello() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let c: CommunityId = g.community_id();
    feed(&mut s, whole(&member_event(c, 1)), NOW);
    host.take(&mut s);
    let sent = reconnect(&mut host, &mut s, &g);
    assert_eq!(kinds(&sent), ["session.hello", "sync.resume"]);
    assert_eq!(resume_of(&sent[1]).member_after, 1);
    // What the host sent while the client was away comes with the resume's answer.
    let page = json!({ "member": { "events": [member_event(c, 2), member_event(c, 3)], "has_more": false } });
    let e = feed(
        &mut s,
        host.ok(sent[1].request_id.unwrap(), &page),
        NOW + 1_200,
    );
    assert_eq!(sequences(&e), [2, 3], "{e:?}");
    assert_eq!(s.cursors().member(), 3);
}

#[test]
fn an_unbound_hello_sends_no_resume() {
    let g = make_genesis();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let mut host = FakeHost::new();
    assert_eq!(kinds(&host.take(&mut s)), ["session.hello"]);
}

#[test]
fn once_viewing_is_said_the_catch_up_names_only_the_viewed_channel() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    s.cursors_mut().set_channel(ch(1), 5);
    s.cursors_mut().set_channel(ch(2), 7);
    s.cursors_mut().set_channel(ch(3), 9);
    // Before the client said what it views, every channel is named.
    let sent = reconnect(&mut host, &mut s, &g);
    assert_eq!(resume_of(&sent[1]).channels.len(), 3);
    s.set_viewing(Some(ch(2)), NOW + 2_000).unwrap();
    host.take(&mut s);
    let sent = reconnect(&mut host, &mut s, &g);
    let named: Vec<_> = resume_of(&sent[1])
        .channels
        .iter()
        .map(|c| (c.channel_id, c.after))
        .collect();
    assert_eq!(named, [(ch(2), 7)]);
}

#[test]
fn a_background_channel_listed_as_new_only_records_its_head() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    s.cursors_mut().set_channel(ch(1), 5);
    s.cursors_mut().set_channel(ch(2), 7);
    s.set_viewing(Some(ch(1)), NOW).unwrap();
    host.take(&mut s);
    let sent = reconnect(&mut host, &mut s, &g);
    let page = json!({ "member": { "events": [], "has_more": false },
        "channels": [{ "channel_id": ch(1), "events": [], "has_more": false }],
        "new": [{ "channel_id": ch(2), "head_seq": 20, "floor": 0 }] });
    feed(
        &mut s,
        host.ok(sent[1].request_id.unwrap(), &page),
        NOW + 1_200,
    );
    s.poll_timeouts(NOW + 1_300);
    assert!(
        host.take(&mut s)
            .iter()
            .all(|e| !e.kind.starts_with("sync.")),
        "nothing more is read now"
    );
    assert_eq!(s.cursors().unread(&ch(2)), 13);
    assert_eq!(s.cursors().channel(&ch(2)), Some(7));
}

#[test]
fn follow_ups_go_two_at_a_time_and_the_viewed_channel_first() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    for n in 1..=4 {
        s.cursors_mut().set_channel(ch(n), 1);
    }
    let sent = reconnect(&mut host, &mut s, &g);
    let page = page_more(&[ch(1), ch(2), ch(3), ch(4)]);
    feed(
        &mut s,
        host.ok(sent[1].request_id.unwrap(), &page),
        NOW + 1_200,
    );
    let first = host.take(&mut s);
    assert_eq!(
        kinds(&first),
        ["sync.events", "sync.events"],
        "two at a time"
    );
    assert_eq!(events_of(&first[0]).channel_id, Some(ch(1)));
    let empty = json!({ "events": [], "has_more": false });
    feed(
        &mut s,
        host.ok(first[0].request_id.unwrap(), &empty),
        NOW + 1_300,
    );
    let next = host.take(&mut s);
    assert_eq!(kinds(&next), ["sync.events"], "one more as one is answered");
    assert_eq!(events_of(&next[0]).channel_id, Some(ch(3)));

    // Viewing channel 4: it goes before the others, which are left for when they are viewed.
    let mut s = bound_session(&mut host, &g);
    for n in 1..=4 {
        s.cursors_mut().set_channel(ch(n), 1);
    }
    let sent = reconnect(&mut host, &mut s, &g);
    s.set_viewing(Some(ch(4)), NOW + 1_150).unwrap();
    host.take(&mut s);
    let page = json!({ "member": { "events": [], "has_more": true },
        "channels": [{ "channel_id": ch(1), "events": [], "has_more": true },
                     { "channel_id": ch(4), "events": [], "has_more": true }] });
    feed(
        &mut s,
        host.ok(sent[1].request_id.unwrap(), &page),
        NOW + 1_200,
    );
    let follow = host.take(&mut s);
    let streams: Vec<_> = follow
        .iter()
        .map(|e| {
            let r = events_of(e);
            (r.stream, r.channel_id)
        })
        .collect();
    assert_eq!(
        streams,
        [(Stream::Member, None), (Stream::Channel, Some(ch(4)))]
    );
    assert!(
        s.cursors().unread(&ch(1)) > 0,
        "a channel left behind shows unread"
    );
    assert!(
        !feed(
            &mut s,
            host.ok(
                follow[0].request_id.unwrap(),
                &json!({ "events": [], "has_more": false })
            ),
            NOW + 1_300
        )
        .iter()
        .any(|e| matches!(e, ClientEvent::ProtocolError(_)))
    );
}
