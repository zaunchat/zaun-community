//! The dialled address (§4.2 field 5, F1): a welcome proving a community is accepted only
//! from an address its delegation lists, so an invitation secret never goes to a relay.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::member::{InvitePayload, redeem_body};
use zaun_community_protocol::client::owner::Genesis;
use zaun_community_protocol::client::{
    ClientError, ClientEvent, Dialled, ExpectedHost, Session, SessionConfig, SessionState,
    WelcomeError,
};
use zaun_community_protocol::command::invite::Redeem;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{Challenge, InviteSecret};

/// A relay's own address: everything else in its welcome is the real host's.
const RELAY: &str = "simplex:/contact#/?v=2-7&smp=relay";

fn dialled_at(g: &Genesis, dialled: Dialled) -> Session {
    let mut config = SessionConfig::new(
        ExpectedHost::Key(key(HOST).public_key()),
        Some(g.community_id()),
    );
    config.dialled = dialled;
    Session::new(config)
}

/// Says hello and feeds the host's welcome for `g`.
fn welcome(host: &mut FakeHost, s: &mut Session, g: &Genesis) -> Vec<ClientEvent> {
    s.hello(NOW).unwrap();
    let hello = host.take(s).remove(0);
    feed(s, host.welcome(&hello, Some(g), None, None), NOW)
}

fn payload(g: &Genesis, address: &str) -> InvitePayload {
    InvitePayload {
        community_id: g.community_id(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_address: address.into(),
        invite_secret: InviteSecret::from_bytes([9; 32]),
        expires_at: None,
        protocol_min: 1,
        protocol_max: 1,
    }
}

fn redeem(g: &Genesis) -> Redeem {
    let challenge = Challenge::from_bytes([0xc3; 32]);
    redeem_body(&payload(g, RELAY), &key(MEMBER), challenge, "m", NOW).unwrap()
}

#[test]
fn a_welcome_valid_in_every_way_but_dialled_at_an_undelegated_address_is_refused() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = dialled_at(&g, Dialled::Address(RELAY.into()));
    let events = welcome(&mut host, &mut s, &g);
    let refused = WelcomeError::HostAddressNotDelegated;
    assert!(
        matches!(&events[..], [ClientEvent::WelcomeRejected(e)] if *e == refused),
        "{events:?}"
    );
    assert_eq!(s.state(), &SessionState::Failed(refused.clone()));
    // Nothing secret goes out: the session sends nothing more.
    let sent = s.send(&redeem(&g), Some(g.community_id()), None, NOW);
    assert_eq!(sent.unwrap_err(), ClientError::Failed(refused));
    assert!(host.take(&mut s).is_empty());
}

#[test]
fn an_invitation_secret_waits_and_never_leaves_for_an_undelegated_address() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = dialled_at(&g, Dialled::Address(RELAY.into()));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    // Queued before the welcome: it waits for the welcome, which fails.
    assert_eq!(
        s.send(&redeem(&g), Some(g.community_id()), None, NOW)
            .unwrap_err(),
        ClientError::NotReady
    );
    feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW);
    assert!(host.take(&mut s).is_empty());
}

#[test]
fn an_address_that_differs_by_one_byte_is_not_delegated() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = dialled_at(&g, Dialled::Address(format!("{ADDRESS} ")));
    let events = welcome(&mut host, &mut s, &g);
    assert!(
        matches!(
            &events[..],
            [ClientEvent::WelcomeRejected(
                WelcomeError::HostAddressNotDelegated
            )]
        ),
        "{events:?}"
    );
}

#[test]
fn an_unsaid_address_refuses_a_community_but_not_an_unbound_host() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = dialled_at(&g, Dialled::Unknown);
    let events = welcome(&mut host, &mut s, &g);
    assert!(
        matches!(
            &events[..],
            [ClientEvent::WelcomeRejected(
                WelcomeError::HostAddressNotDelegated
            )]
        ),
        "{events:?}"
    );
    // No community proven (the creator's first session): nothing to compare.
    let mut s = Session::new(SessionConfig::new(
        ExpectedHost::Key(key(HOST).public_key()),
        None,
    ));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, None, None, None), NOW);
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
}

#[test]
fn the_delegated_address_and_a_local_link_are_accepted() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    for dialled in [Dialled::Address(ADDRESS.into()), Dialled::Local] {
        let mut s = dialled_at(&g, dialled);
        let events = welcome(&mut host, &mut s, &g);
        assert!(
            matches!(events[..], [ClientEvent::Welcome(_)]),
            "{events:?}"
        );
    }
}

#[test]
fn an_invitation_link_session_is_dialled_at_the_links_address() {
    let g = make_genesis();
    let payload = payload(&g, RELAY);
    let config = payload.session_config();
    assert_eq!(config.dialled, Dialled::Address(RELAY.into()));
    let mut host = FakeHost::new();
    let mut s = Session::new(config);
    let events = welcome(&mut host, &mut s, &g);
    assert!(
        matches!(
            &events[..],
            [ClientEvent::WelcomeRejected(
                WelcomeError::HostAddressNotDelegated
            )]
        ),
        "{events:?}"
    );
}
