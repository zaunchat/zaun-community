//! A member removed while its client was away (specification §6.1): what the host sent then
//! arrives before the next welcome and is dropped; the host's welcome without a binding and
//! the `member.removed` after it reach the application.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use serde_json::json;
use zaun_community_protocol::client::{ClientEvent, ProtocolError};
use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope};
use zaun_community_protocol::event::{Event, RemovalReason};

#[test]
fn a_removal_said_again_after_the_welcome_reaches_the_application() {
    let g = make_genesis();
    let c = g.community_id();
    let mut host = FakeHost::new();
    // The client starts again (a new session for the community it was bound in).
    let mut s = session(Some(c));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    // What the host sent at the ban, queued while the client was away: dropped before the
    // welcome, and the uncorrelated BANNED does not fail the hello.
    let removed = event_value(
        c,
        "live",
        None,
        None,
        "member.removed",
        json!({ "reason": { "t": "banned" } }),
    );
    let early = feed(&mut s, whole(&removed), NOW);
    assert!(
        matches!(
            early[..],
            [ClientEvent::ProtocolError(ProtocolError::NotReady)]
        ),
        "{early:?}"
    );
    let banned = ResponseEnvelope::error(None, ErrorBody::banned());
    let early = feed(
        &mut s,
        frame(&serde_json::to_string(&banned).unwrap(), BUDGET),
        NOW,
    );
    assert!(
        matches!(
            early[..],
            [ClientEvent::ProtocolError(
                ProtocolError::UncorrelatedError(_)
            )]
        ),
        "{early:?}"
    );
    // The host keeps the connection: a welcome without a binding, then the removal again.
    let welcome = feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW + 1);
    match &welcome[..] {
        [ClientEvent::Welcome(w)] => assert!(w.binding.is_none()),
        other => panic!("{other:?}"),
    }
    let again = feed(&mut s, whole(&removed), NOW + 2);
    match &again[..] {
        [ClientEvent::Event(e)] => {
            assert_eq!(e.envelope.community_id, c);
            assert!(
                matches!(&e.event, Event::MemberRemoved(r) if r.reason == RemovalReason::Banned)
            );
        }
        other => panic!("{other:?}"),
    }
}
