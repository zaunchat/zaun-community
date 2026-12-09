//! Live transport test against a **local** smp-server (never a public one).
//!
//! ```sh
//! export ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start)   # smp://…@127.0.0.1:PORT
//! cargo test -p zaun-host --test it live_local:: -- --ignored
//! scripts/local-smp/smp-server.sh stop
//! ```
//!
//! A `Host` (with a tiny echo core in place of the engine) and a member `simplex_client::Client`
//! run [`common::member_round_trip`] over a real relay; `in_memory.rs` runs the same scenario
//! on `simplex-client`'s in-memory server on every `cargo test`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::sync::Arc;

use common::{EchoCore, member_round_trip};
use crossbeam_channel::unbounded;
use simplex_client::Client;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_protocol::crypto::SecretKey;
use zaun_host::transport::wire;
use zaun_host::{Host, HostConfig, Passphrase};

/// `ZAUN_LIVE_SMP`, refusing anything but a loopback server.
fn local_smp() -> Option<String> {
    let smp = std::env::var("ZAUN_LIVE_SMP").ok()?;
    let host = smp.rsplit_once('@').map(|(_, h)| h).unwrap_or_default();
    assert!(
        ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|l| host.starts_with(l)),
        "live tests only run against a local smp-server"
    );
    Some(smp)
}

#[test]
#[ignore = "needs a local smp-server: set ZAUN_LIVE_SMP (scripts/local-smp)"]
fn a_member_reaches_the_engine_and_hears_back_over_a_local_relay() {
    let Some(smp) = local_smp() else {
        eprintln!("ZAUN_LIVE_SMP is not set; skipping");
        return;
    };
    let dir = tempfile::Builder::new()
        .prefix("zaun-live")
        .tempdir()
        .unwrap();
    let passphrase = Passphrase::new("live-test-only".to_owned().into()).unwrap();
    let key = SecretKey::generate().unwrap();
    let mut config = HostConfig::new(dir.path().join("host"), key, passphrase, vec![smp.clone()]);
    config.log_level = zaun_host::log::Level::Debug;
    let (seen_tx, seen) = unbounded();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let host = Host::start_with(config, clock, move || Ok(EchoCore(seen_tx))).unwrap();
    assert!(!host.address().is_empty());

    let member = Client::builder(dir.path().join("member"))
        .name("member")
        .key("live-test-only")
        .data_tag(wire::DATA_TAG)
        .relay(smp)
        .start()
        .unwrap();
    member_round_trip(host, &seen, &member);
    member.close();
}
