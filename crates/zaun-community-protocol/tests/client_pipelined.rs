//! Read-only sync commands may go right behind the hello of a bound session (§6.3 "Pipelined
//! resumption"): answered after the welcome, never reported before it verified, never resent.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::{ClientError, ClientEvent};
use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::command::sync::{Snapshot, SnapshotPage, SnapshotPart};

fn part() -> Snapshot {
    Snapshot {
        part: SnapshotPart::Roles,
        after: None,
        limit: None,
        rev: None,
    }
}

fn empty_page() -> SnapshotPage {
    SnapshotPage {
        as_of_member_seq: 0,
        items: Vec::new(),
        next: None,
        rev: None,
    }
}

fn responses(events: &[ClientEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, ClientEvent::Response(_)))
        .count()
}

#[test]
fn a_snapshot_goes_behind_the_hello_and_is_answered_after_the_welcome() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    s.hello(NOW).unwrap();
    let id = s.send_behind_hello(&part(), NOW).unwrap();
    let sent = host.take(&mut s);
    let kinds: Vec<&str> = sent.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["session.hello", "sync.resume", "sync.snapshot"],
        "hello, its catch-up and the snapshot together"
    );
    let binding = Binding {
        community_id: g.community_id(),
        member_id: member_id(),
    };
    let mut events = feed(
        &mut s,
        host.welcome(&sent[0], Some(&g), Some(binding), None),
        NOW,
    );
    // Not resent after the welcome.
    assert!(host.take(&mut s).is_empty());
    events.extend(feed(&mut s, host.ok(id, &empty_page()), NOW));
    assert!(matches!(events[0], ClientEvent::Welcome(_)), "{events:?}");
    assert_eq!(responses(&events), 1);
}

#[test]
fn an_answer_before_the_welcome_is_not_reported() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    s.hello(NOW).unwrap();
    let id = s.send_behind_hello(&part(), NOW).unwrap();
    let sent = host.take(&mut s);
    // A host out of order: the answer first.
    let early = feed(&mut s, host.ok(id, &empty_page()), NOW);
    assert_eq!(responses(&early), 0, "{early:?}");
    // A refused welcome: nothing from the session is reported either.
    let refused = feed(&mut s, host.welcome(&sent[0], None, None, None), NOW);
    assert!(
        refused
            .iter()
            .all(|e| !matches!(e, ClientEvent::Response(_))),
        "{refused:?}"
    );
}

#[test]
fn only_read_only_sync_commands_and_only_when_bound() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    // Unbound: never.
    let mut fresh = session(Some(g.community_id()));
    fresh.hello(NOW).unwrap();
    assert_eq!(
        fresh.send_behind_hello(&part(), NOW).unwrap_err(),
        ClientError::NotReady
    );
    // Bound, but a command that is not a read-only sync command.
    let mut s = bound_session(&mut host, &g);
    s.hello(NOW).unwrap();
    let ack = zaun_community_protocol::command::sync::Ack {
        member: 0,
        channels: Vec::new(),
    };
    assert_eq!(
        s.send_behind_hello(&ack, NOW).unwrap_err(),
        ClientError::NotReady
    );
}
