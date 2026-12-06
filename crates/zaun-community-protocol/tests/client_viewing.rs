//! Tiered push on the client (§10.5): `set_viewing` tells the host, `channel.activity`
//! records how far a channel is ahead (unread), viewing a channel that is ahead fetches it
//! with `sync.events`, and an event that skips ahead in a channel not viewed (a mention) is
//! reported without a resume.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::{Value, json};
use zaun_community_protocol::client::{ClientEvent, Session, Viewing};
use zaun_community_protocol::command::{Command, sync};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

const CH: &str = "AwMDAwMDAwMDAwMDAwMDAw";

fn ch() -> ChannelId {
    ChannelId::from_bytes([3; 16])
}

fn message(c: CommunityId, seq: u64) -> Value {
    let body = json!({ "message_id": "BQUFBQUFBQUFBQUFBQUFBQ", "author_id": "BwcHBwcHBwcHBwcHBwcHBw",
        "content": "hi", "reply_to": null, "mentions": { "everyone": false, "members": [], "roles": [] },
        "attachments": [] });
    event_value(c, "channel", Some(seq), Some(CH), "message.created", body)
}

fn activity(c: CommunityId, head: u64) -> Value {
    let body = json!({ "channels": [{ "channel_id": CH, "head_seq": head }] });
    event_value(c, "live", None, None, "channel.activity", body)
}

fn sent(host: &mut FakeHost, s: &mut Session) -> Vec<Command> {
    host.take(s)
        .into_iter()
        .map(|env| Command::parse(&env.kind, env.body.get()).unwrap())
        .collect()
}

#[test]
fn a_digest_records_unread_and_viewing_the_channel_fetches_it() {
    let (mut host, mut s, c) = bound_setup();
    s.cursors_mut().set_channel(ch(), 4);
    s.set_viewing(None, NOW).unwrap();
    assert_eq!(s.cursors().viewing(), Viewing::None);
    let out = sent(&mut host, &mut s);
    assert!(matches!(&out[..], [Command::SignalPresence(_)]), "{out:?}");
    let got = feed(&mut s, whole(&activity(c, 9)), NOW);
    assert!(
        matches!(&got[..], [ClientEvent::Event(r)] if matches!(r.event, Event::ChannelActivity(_)))
    );
    assert_eq!(s.cursors().remote_head(&ch()), 9);
    assert_eq!(s.cursors().unread(&ch()), 5);
    // Not viewed: nothing is fetched.
    assert!(
        sent(&mut host, &mut s)
            .iter()
            .all(|c| matches!(c, Command::SyncAck(_)))
    );
    s.set_viewing(Some(ch()), NOW + 1).unwrap();
    let out = sent(&mut host, &mut s);
    let fetch = out.iter().find_map(|c| match c {
        Command::SyncEvents(e) => Some(*e),
        _ => None,
    });
    let want = sync::Events {
        stream: zaun_community_protocol::command::object::Stream::Channel,
        channel_id: Some(ch()),
        after: 4,
        limit: 200,
    };
    assert_eq!(fetch, Some(want));
}

#[test]
fn a_mention_ahead_in_a_channel_not_viewed_is_reported_without_a_resume() {
    let (mut host, mut s, c) = bound_setup();
    s.cursors_mut().set_channel(ch(), 4);
    s.set_viewing(None, NOW).unwrap();
    host.take(&mut s);
    let got = feed(&mut s, whole(&message(c, 7)), NOW);
    assert!(
        matches!(&got[..], [ClientEvent::Event(r)] if r.envelope.sequence == Some(7)),
        "{got:?}"
    );
    assert_eq!(s.cursors().channel(&ch()), Some(4), "the cursor stays");
    assert_eq!(s.cursors().unread(&ch()), 3);
    let out = sent(&mut host, &mut s);
    assert!(
        !out.iter()
            .any(|c| matches!(c, Command::SyncResume(_) | Command::SyncEvents(_))),
        "{out:?}"
    );
}

#[test]
fn a_digest_for_the_viewed_channel_ahead_of_the_cursor_fetches_it() {
    let (mut host, mut s, c) = bound_setup();
    s.cursors_mut().set_channel(ch(), 4);
    s.set_viewing(Some(ch()), NOW).unwrap();
    let out = sent(&mut host, &mut s);
    assert!(
        !out.iter().any(|c| matches!(c, Command::SyncEvents(_))),
        "nothing known ahead yet: {out:?}"
    );
    feed(&mut s, whole(&activity(c, 6)), NOW + 1);
    let out = sent(&mut host, &mut s);
    let after: Vec<u64> = out
        .iter()
        .filter_map(|c| match c {
            Command::SyncEvents(e) if e.channel_id == Some(ch()) => Some(e.after),
            _ => None,
        })
        .collect();
    assert_eq!(after, [4]);
}

#[test]
fn before_viewing_is_said_a_skip_ahead_is_still_a_gap() {
    let (mut host, mut s, c) = bound_setup();
    s.cursors_mut().set_channel(ch(), 4);
    let got = feed(&mut s, whole(&message(c, 7)), NOW);
    assert!(got.iter().any(|e| matches!(e, ClientEvent::Gap(_))));
    let out = sent(&mut host, &mut s);
    assert!(
        out.iter().any(|c| matches!(c, Command::SyncResume(_))),
        "{out:?}"
    );
}
