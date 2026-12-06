//! A pair the session holds is named in the hello and may be left out of the welcome; it is
//! then verified as if the host had sent it (§6.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::owner::{self, Genesis};
use zaun_community_protocol::client::{
    ClientEvent, ExpectedHost, Session, SessionConfig, WelcomeError,
};
use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::DescriptorHash;

fn binding(g: &Genesis) -> Binding {
    Binding {
        community_id: g.community_id(),
        member_id: member_id(),
    }
}

/// A restarted session for `g`'s community that holds `held`.
fn restarted(g: &Genesis, held: Option<&Genesis>) -> Session {
    let mut config = SessionConfig::new(ExpectedHost::Key(key(HOST).public_key()), None);
    config.binding = Some(binding(g));
    config.held_pair = held.map(|h| (h.descriptor.to_json(), h.delegation.to_json()));
    Session::new(config)
}

#[test]
fn the_hello_names_the_held_pair_and_a_welcome_without_it_verifies() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = restarted(&g, Some(&g));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let named = hello_body(&hello).held_descriptor.unwrap();
    let expected = crypto::content_hash(&g.descriptor.to_json().bytes);
    assert_eq!(named, DescriptorHash::from_bytes(expected));

    let events = feed(
        &mut s,
        host.welcome_leaving_out(&hello, &g, Some(binding(&g))),
        NOW,
    );
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    let pair = s.community().unwrap();
    assert_eq!(pair.descriptor().object().community_id, g.community_id());
}

#[test]
fn a_welcome_without_a_pair_the_hello_did_not_name_is_refused() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = restarted(&g, None);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    assert!(hello_body(&hello).held_descriptor.is_none());
    let events = feed(
        &mut s,
        host.welcome_leaving_out(&hello, &g, Some(binding(&g))),
        NOW,
    );
    assert!(
        matches!(
            events[..],
            [ClientEvent::WelcomeRejected(WelcomeError::MissingCommunity)]
        ),
        "{events:?}"
    );
}

/// A host that leaves out a pair of another community cannot make the client accept it: the
/// held pair is the one checked, and the proof must name it.
#[test]
fn the_proof_must_match_the_held_pair() {
    let g = make_genesis();
    let content = owner::DescriptorContent::new("Elsewhere");
    let other = owner::genesis(
        &key(ROOT2),
        &key(OTHER).public_key(),
        &key(MEMBER).public_key(),
        content,
        &host_info(),
        NOW,
    )
    .unwrap();
    assert_ne!(g.community_id(), other.community_id());
    let mut host = FakeHost::new();
    let mut s = restarted(&g, Some(&g));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(
        &mut s,
        host.welcome_leaving_out(&hello, &other, Some(binding(&g))),
        NOW,
    );
    assert!(
        matches!(events[..], [ClientEvent::WelcomeRejected(_)]),
        "{events:?}"
    );
}

#[test]
fn a_full_welcome_replaces_the_held_pair_for_the_next_hello() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = restarted(&g, None);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    feed(
        &mut s,
        host.welcome(&hello, Some(&g), Some(binding(&g)), None),
        NOW,
    );
    s.hello(NOW).unwrap();
    let again = host.take(&mut s).remove(0);
    assert!(hello_body(&again).held_descriptor.is_some());
}
