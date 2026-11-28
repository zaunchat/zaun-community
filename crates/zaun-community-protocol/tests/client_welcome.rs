//! `session.welcome` verification failures (§4.5, §6.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::ProtocolError;
use zaun_community_protocol::client::{
    ClientError, ClientEvent, ExpectedHost, Session, SessionConfig, SessionState, WelcomeError,
};
use zaun_community_protocol::command::community;
use zaun_community_protocol::ids::Nonce;
use zaun_community_protocol::signed::{SessionProofError, SignedError};

#[test]
fn welcome_from_the_wrong_host_key_is_rejected() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let config = SessionConfig::new(
        ExpectedHost::Key(key(OTHER).public_key()),
        Some(g.community_id()),
    );
    let mut s = Session::new(config);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    assert!(matches!(
        events[..],
        [ClientEvent::WelcomeRejected(WelcomeError::Host)]
    ));
    assert_eq!(s.state(), &SessionState::Failed(WelcomeError::Host));
    let err = s.send(&community::Get {}, None, None, NOW).unwrap_err();
    assert_eq!(err, ClientError::Failed(WelcomeError::Host));
}

#[test]
fn welcome_with_a_wrong_nonce_is_rejected() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let stale = Some(Nonce::from_bytes([9; 32]));
    let events = feed(&mut s, host.welcome(&hello, Some(&g), None, stale), NOW);
    let expected = WelcomeError::Proof(SessionProofError::Nonce);
    assert!(
        matches!(&events[..], [ClientEvent::WelcomeRejected(e)] if *e == expected),
        "{events:?}"
    );
}

#[test]
fn welcome_without_the_expected_community_is_rejected() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, None, None, None), NOW);
    assert!(matches!(
        events[..],
        [ClientEvent::WelcomeRejected(WelcomeError::MissingCommunity)]
    ));
}

#[test]
fn a_proof_not_signed_by_the_pinned_host_key_is_rejected() {
    // The welcome claims the expected key and id, but the impostor lacks the private key.
    let g = make_genesis();
    let mut host = FakeHost::new();
    host.proof_key = Some(key(OTHER));
    let mut s = session(Some(g.community_id()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    assert!(
        matches!(
            &events[..],
            [ClientEvent::WelcomeRejected(WelcomeError::Proof(
                SessionProofError::Signed(SignedError::Signature(_))
            ))]
        ),
        "{events:?}"
    );
}

#[test]
fn events_are_dropped_unless_the_welcome_verified() {
    let g = make_genesis();
    let c = g.community_id();
    let mut host = FakeHost::new();
    let mut s = session(Some(c));
    // Before any hello.
    let e = feed(&mut s, whole(&member_event(c, 1)), NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::NotReady)]
    ));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let stale = Some(Nonce::from_bytes([9; 32]));
    feed(&mut s, host.welcome(&hello, Some(&g), None, stale), NOW);
    // After a failed welcome: nothing applies, nothing can be sent, no new hello.
    let e = feed(&mut s, whole(&member_event(c, 1)), NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::NotReady)]
    ));
    assert_eq!(s.cursors().member(), 0);
    assert!(matches!(s.hello(NOW), Err(ClientError::Failed(_))));
}
