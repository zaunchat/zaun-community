//! Helpers for `live_e2e`: the host process, the participants, waiting and lookups. Time is
//! read through the engine's `SystemClock` (`Instant::now` is denied workspace-wide).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod files;
pub mod flow;
pub mod host_proc;
mod lookup;
pub mod peer;
pub mod posts;
pub mod pq;
pub mod report;
pub mod restart;
pub mod sockets;

use std::path::PathBuf;
use std::time::Duration;

use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_protocol::client::ClientEvent;

pub use lookup::{created_with, raw_errors, raw_responses, raw_sent, response};
use peer::Peer;

/// Wall-clock milliseconds.
pub fn now_ms() -> u64 {
    SystemClock.now_ms()
}

/// `ZAUN_LIVE_SMP`, refusing anything but a loopback server.
pub fn local_smp() -> Option<String> {
    let smp = std::env::var("ZAUN_LIVE_SMP").ok()?;
    let host = smp.rsplit_once('@').map(|(_, h)| h).unwrap_or_default();
    assert!(
        host.starts_with("127.0.0.1:") || host.starts_with("localhost:"),
        "live tests only run against a local smp-server, got {host}"
    );
    Some(smp)
}

/// A fresh run directory under `$ZAUN_LIVE_DIR`, else `$XDG_CACHE_HOME/zaun-live`, else
/// `$HOME/.cache/zaun-live` (never the small /tmp).
pub fn run_dir() -> PathBuf {
    let base = std::env::var_os("ZAUN_LIVE_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(|c| PathBuf::from(c).join("zaun-live")))
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME").expect("HOME is set");
            PathBuf::from(home).join(".cache/zaun-live")
        });
    let dir = base.join(format!("run-{}", now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The polling step.
pub fn pause() {
    std::thread::sleep(Duration::from_millis(10));
}

/// Pumps `peers` until `done` holds, or panics naming `what` after `secs` seconds.
pub fn wait(
    peers: &mut [&mut Peer],
    secs: u64,
    what: &str,
    mut done: impl FnMut(&[&mut Peer]) -> bool,
) {
    let deadline = now_ms() + secs * 1000;
    loop {
        for p in peers.iter_mut() {
            p.pump();
        }
        if done(peers) {
            return;
        }
        assert!(
            now_ms() < deadline,
            "timed out after {secs} s waiting for {what}"
        );
        pause();
    }
}

/// Panics on a rejected welcome or a protocol error worth seeing.
pub fn check_inbox(peer: &Peer) {
    for (_, e) in &peer.inbox {
        if let ClientEvent::WelcomeRejected(err) = e {
            panic!("{}: welcome rejected: {err:?}", peer.name);
        }
    }
}
