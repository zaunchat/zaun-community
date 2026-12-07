//! Client framing and reassembly round trips (§5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "client_host.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::client::{ClientEvent, ProtocolError, Session, SessionConfig};
use zaun_community_protocol::client::{ExpectedHost, owner};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::session::HostAttachments;
use zaun_community_protocol::command::{Command, community};

/// A session that verified a welcome with no community (the owner's create flow).
fn unbound_ready(host: &mut FakeHost, budget: usize) -> Session {
    let mut config = SessionConfig::new(ExpectedHost::Key(key(HOST).public_key()), None);
    config.text_budget = budget;
    let mut s = Session::new(config);
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    assert!(hello_body(&hello).community_id.is_none());
    let events = feed(&mut s, host.welcome(&hello, None, None, None), NOW);
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    s
}

#[test]
fn fragmented_command_reassembles_at_the_host() {
    let mut host = FakeHost::new();
    let mut s = unbound_ready(&mut host, 2_000);
    let genesis = make_genesis();
    let challenge = s.host_challenge().unwrap();
    let body = owner::create_body(&genesis, &key(MEMBER), challenge, "Owner", NOW).unwrap();
    let id = s
        .send(&body, Some(genesis.community_id()), None, NOW)
        .unwrap();
    let texts = s.drain_transmit();
    assert!(
        texts.len() > 1,
        "a create envelope must fragment at 2 000 B"
    );
    assert!(texts.iter().all(|t| t.len() <= 2_000));
    let json: Vec<String> = texts.iter().filter_map(|t| host.reassemble(t)).collect();
    assert_eq!(json.len(), 1);
    let env = zaun_community_protocol::envelope::parse_command(&json[0], None).unwrap();
    assert_eq!(env.request_id, Some(id));
    assert!(matches!(
        Command::parse(&env.kind, env.body.get()).unwrap(),
        Command::CommunityCreate(_)
    ));
}

#[test]
fn fragmented_response_reassembles_in_any_order() {
    let mut host = FakeHost::new();
    let mut s = unbound_ready(&mut host, BUDGET);
    let id = s.send(&community::Get {}, None, None, NOW).unwrap();
    host.take(&mut s);
    // A large response body, split into many fragments, delivered out of order.
    let big = serde_json::json!({ "padding": "é".repeat(4_000) });
    host.budget = 1_000;
    let mut texts = host.ok(id, &big);
    assert!(texts.len() > 4);
    texts.reverse();
    let events = feed(&mut s, texts, NOW + 10);
    let [ClientEvent::Response(r)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(r.request_id, id);
    let raw = r.result.as_ref().unwrap();
    let value: serde_json::Value = serde_json::from_str(raw.get()).unwrap();
    assert_eq!(value, big);
}

#[test]
fn non_protocol_and_unknown_prefix_are_ignored() {
    let mut host = FakeHost::new();
    let mut s = unbound_ready(&mut host, BUDGET);
    let e = s.receive("hello there", NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::NotProtocol)]
    ));
    let e = s.receive("zaun:2:{}", NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::UnknownPrefix)]
    ));
    let e = s.receive("zaun:1:{not json", NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::MalformedEnvelope)]
    ));
    let e = s.receive("zaun:1f:AAAAAAAAAAA:0:1:x", NOW);
    assert!(matches!(
        e[..],
        [ClientEvent::ProtocolError(ProtocolError::MalformedFragment)]
    ));
    // The session still works.
    let id = s.send(&community::Leave {}, None, None, NOW).unwrap();
    host.take(&mut s);
    let e = feed(&mut s, host.ok(id, &Empty {}), NOW);
    assert!(matches!(&e[..], [ClientEvent::Response(r)] if r.result.is_ok()));
}

#[test]
fn stale_fragments_expire() {
    let mut host = FakeHost::new();
    let mut s = unbound_ready(&mut host, BUDGET);
    let id = s.send(&community::Get {}, None, None, NOW).unwrap();
    host.take(&mut s);
    host.budget = 200;
    let texts = host.ok(id, &serde_json::json!({ "padding": "x".repeat(500) }));
    let (first, rest) = texts.split_first().unwrap();
    assert!(s.receive(first, NOW).is_empty());
    s.poll_timeouts(NOW + 61_000);
    // The rest alone cannot complete the frame.
    let events = feed(&mut s, rest.to_vec(), NOW + 61_000);
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, ClientEvent::Response(_)))
    );
}

#[test]
fn the_verified_welcome_carries_the_hosts_file_servers() {
    let mut host = FakeHost::new();
    let servers =
        vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
    host.attachments = Some(HostAttachments {
        max_bytes: 1_000,
        file_servers: servers.clone(),
        relay_ttl_s: 165_600,
        keep: false,
    });
    let mut s = Session::new(SessionConfig::new(
        ExpectedHost::Key(key(HOST).public_key()),
        None,
    ));
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let events = feed(&mut s, host.welcome(&hello, None, None, None), NOW);
    let [ClientEvent::Welcome(w)] = &events[..] else {
        panic!("{events:?}");
    };
    let a = w.attachments.as_ref().unwrap();
    assert_eq!((a.max_bytes, &a.file_servers), (1_000, &servers));
}
