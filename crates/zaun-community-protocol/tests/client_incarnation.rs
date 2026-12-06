//! The host database's incarnation (§6.3, F9): cursors from another incarnation (a host
//! restored from a backup) are dropped, and every stream is rebuilt.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::{Value, json};
use zaun_community_protocol::client::owner::Genesis;
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_community_protocol::command::object::{Binding, Stream};
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{ChannelId, CommunityId, HostId, Incarnation};

const CHANNEL: &str = "AwMDAwMDAwMDAwMDAwMDAw";

fn channel_event(c: CommunityId, seq: u64) -> Value {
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

fn binding(g: &Genesis) -> Binding {
    Binding {
        community_id: g.community_id(),
        member_id: member_id(),
    }
}

/// A bound session whose cursors are at member 3 and channel 2.
fn caught_up(host: &mut FakeHost, g: &Genesis) -> Session {
    let mut s = bound_session(host, g);
    for seq in 1..=3 {
        feed(&mut s, whole(&member_event(g.community_id(), seq)), NOW);
    }
    for seq in 1..=2 {
        feed(&mut s, whole(&channel_event(g.community_id(), seq)), NOW);
    }
    assert_eq!(s.cursors().member(), 3);
    s
}

fn host_id() -> HostId {
    crypto::host_id(&key(HOST).public_key())
}

fn resyncs(events: &[ClientEvent]) -> Vec<(Stream, Option<ChannelId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            ClientEvent::ResyncRequired { stream, channel_id } => Some((*stream, *channel_id)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_same_incarnation_keeps_the_cursors() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = caught_up(&mut host, &g);
    assert_eq!(s.incarnation(), Some((host_id(), host.incarnation)));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(&g), Some(binding(&g)), None),
        NOW,
    );
    assert!(resyncs(&events).is_empty(), "{events:?}");
    assert_eq!(s.cursors().member(), 3);
}

#[test]
fn a_new_incarnation_drops_the_cursors_and_resyncs_every_stream() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = caught_up(&mut host, &g);
    let channel = ChannelId::from_b64(CHANNEL).unwrap();
    // The host was restored from a backup while the client was away.
    host.incarnation = Incarnation::from_bytes([0x2d; 16]);
    s.hello(NOW).unwrap();
    // A resume pipelined behind the hello carries the old cursors.
    let resume = s.cursors().resume_bodies().remove(0);
    s.send_behind_hello(&resume, NOW).unwrap();
    let sent = host.take(&mut s);
    assert_eq!(sent.len(), 2);
    let events = feed(
        &mut s,
        host.welcome(&sent[0], Some(&g), Some(binding(&g)), None),
        NOW,
    );
    assert!(matches!(events[0], ClientEvent::Welcome(_)), "{events:?}");
    assert_eq!(
        resyncs(&events),
        [(Stream::Member, None), (Stream::Channel, Some(channel))]
    );
    assert_eq!(s.cursors().member(), 0);
    assert_eq!(s.cursors().channel(&channel), None);
    assert_eq!(s.incarnation(), Some((host_id(), host.incarnation)));
    // The stale resume is neither resent nor applied when its answer arrives.
    assert!(host.take(&mut s).is_empty());
    assert_eq!(s.pending_count(), 0);
    let page =
        json!({ "member": { "events": [member_event(g.community_id(), 9)], "has_more": false } });
    let late = feed(&mut s, host.ok(sent[1].request_id.unwrap(), &page), NOW);
    assert!(sequences(&late).is_empty(), "{late:?}");
    assert_eq!(s.cursors().member(), 0);
}

#[test]
fn a_restored_session_compares_with_the_persisted_incarnation() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let old = caught_up(&mut host, &g);
    // The application persisted the cursors with their incarnation, and restarts.
    let mut config = config(None);
    config.binding = Some(binding(&g));
    let mut s = Session::new(config);
    s.set_incarnation(old.incarnation());
    s.cursors_mut().set_member(old.cursors().member());
    host.incarnation = Incarnation::from_bytes([0x2d; 16]);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(&g), Some(binding(&g)), None),
        NOW,
    );
    assert_eq!(resyncs(&events), [(Stream::Member, None)]);
    assert_eq!(s.cursors().member(), 0);
}

#[test]
fn a_first_welcome_adopts_the_incarnation_without_a_resync() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    assert_eq!(s.incarnation(), None);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    assert!(resyncs(&events).is_empty(), "{events:?}");
    assert_eq!(s.incarnation(), Some((host_id(), host.incarnation)));
}

#[test]
fn another_host_continues_the_streams_so_its_incarnation_keeps_the_cursors() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    // Cursors from the host the community moved away from (§8.9).
    let mut config = config(None);
    config.binding = Some(binding(&g));
    let mut s = Session::new(config);
    let old_host = crypto::host_id(&key(OTHER).public_key());
    s.set_incarnation(Some((old_host, Incarnation::from_bytes([0x77; 16]))));
    s.cursors_mut().set_member(3);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(&g), Some(binding(&g)), None),
        NOW,
    );
    assert!(resyncs(&events).is_empty(), "{events:?}");
    assert_eq!(s.cursors().member(), 3);
    assert_eq!(s.incarnation(), Some((host_id(), host.incarnation)));
}
