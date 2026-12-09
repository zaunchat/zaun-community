//! Plain SimpleX texts sent to the host's address (by anyone with it) are not kept in the
//! host's SimpleX store (threat model I1): the host ignores them, so it does not keep them
//! either. On `simplex-client`'s in-memory SMP server, with no network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::{EchoCore, hello_frame, recv, wait_for};
use crossbeam_channel::unbounded;
use simplex_client::agent::testing::FakeSmp;
use simplex_client::{ChatRef, Client, Event};
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::crypto::SecretKey;
use zaun_host::transport::wire;
use zaun_host::{Host, HostConfig, Passphrase};

const PASS: &str = "in-memory-test-only";
const TEXT: &str = "hello host, please keep this forever";

fn client(dir: std::path::PathBuf, name: &str, server: &Arc<FakeSmp>) -> Client {
    Client::builder(dir)
        .name(name)
        .key(PASS)
        .data_tag(wire::DATA_TAG)
        .log(std::io::sink())
        .timeout(Duration::from_secs(30))
        .start_in_memory(server)
        .unwrap()
}

#[test]
fn a_plain_text_to_the_host_is_not_kept_in_its_store() {
    let dir = tempfile::Builder::new()
        .prefix("zaun-texts")
        .tempdir()
        .unwrap();
    let server = FakeSmp::new();
    let config = HostConfig::new(
        dir.path().join("host"),
        SecretKey::generate().unwrap(),
        Passphrase::new(PASS.to_owned().into()).unwrap(),
        vec![server.address().to_string()],
    );
    let store = config.simplex_dir.clone();
    let (seen_tx, seen) = unbounded();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let core = move || Ok(EchoCore(seen_tx));
    let host = Host::start_on(config, clock, core, |b| b.start_in_memory(&server)).unwrap();

    let member = client(dir.path().join("member"), "member", &server);
    member.connect(host.address()).unwrap();
    let friend = wait_for(&member, |e| match e {
        Event::FriendAdd(f) => Some(f),
        _ => None,
    });
    let Inbound::Opened(conn) = recv(&seen) else {
        panic!("expected Opened first")
    };
    member.send(ChatRef::Direct(friend.id()), TEXT).unwrap();
    // A frame sent after the text arrives after it: by then the host has seen the text.
    let hello = hello_frame();
    wire::send_frame(&member, friend.id(), &hello).unwrap();
    assert_eq!(recv(&seen), Inbound::Text(conn, hello));
    host.stop();
    member.close();

    // The host's own store, opened again: the member is there, its text is not.
    let reopened = client(store, "host", &server);
    let friends = reopened.friends();
    assert_eq!(friends.len(), 1);
    let kept = friends[0].history(100).unwrap();
    assert!(
        kept.iter().all(|m| m.text() != TEXT),
        "the text was kept: {:?}",
        kept.iter().map(|m| m.text()).collect::<Vec<_>>()
    );
    reopened.close();
}
