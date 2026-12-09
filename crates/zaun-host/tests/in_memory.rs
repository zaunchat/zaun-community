//! The transport scenario of `live_local.rs` ([`common::member_round_trip`]) on
//! `simplex-client`'s in-memory SMP server: the real host, client, agent, ratchets and stores,
//! with no network, so it runs on every `cargo test`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::{EchoCore, member_round_trip};
use crossbeam_channel::unbounded;
use simplex_client::Client;
use simplex_client::agent::testing::FakeSmp;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_protocol::crypto::SecretKey;
use zaun_host::transport::wire;
use zaun_host::{Host, HostConfig, Passphrase};

#[test]
fn a_member_reaches_the_engine_and_hears_back_on_the_in_memory_server() {
    let dir = tempfile::Builder::new()
        .prefix("zaun-mem")
        .tempdir()
        .unwrap();
    let server = FakeSmp::new();
    let passphrase = Passphrase::new("in-memory-test-only".to_owned().into()).unwrap();
    let key = SecretKey::generate().unwrap();
    let relay = server.address().to_string();
    let config = HostConfig::new(dir.path().join("host"), key, passphrase, vec![relay]);
    let (seen_tx, seen) = unbounded();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let core = move || Ok(EchoCore(seen_tx));
    let host = Host::start_on(config, clock, core, |b| b.start_in_memory(&server)).unwrap();

    let member = Client::builder(dir.path().join("member"))
        .name("member")
        .key("in-memory-test-only")
        .data_tag(wire::DATA_TAG)
        .log(std::io::sink())
        .timeout(Duration::from_secs(30))
        .start_in_memory(&server)
        .unwrap();
    member_round_trip(host, &seen, &member);
    member.close();
}
