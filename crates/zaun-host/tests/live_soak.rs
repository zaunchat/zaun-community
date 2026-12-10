//! The soak test: several real clients and hosted bots against a real `zaun-host` on a local
//! relay for a long session, through restarts, a crash, a self-update from the previous stable
//! release, network cuts and a relay restart, failing on any broken invariant (`soak/`).
//!
//! ```sh
//! scripts/soak/run.sh quick       # ~10 min; nightly: ~90 min (see the README, "Soak test")
//! ```
//!
//! Run by hand, it needs at least `ZAUN_LIVE_SMP` (a local smp-server); the script also sets
//! `ZAUN_LIVE_XFTP`, the previous release, the official bots and the recorder bot.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[test]
#[ignore = "a long run: needs a local smp-server (scripts/soak/run.sh)"]
fn soak() {
    let Some(passed) = crate::soak::run() else {
        eprintln!("ZAUN_LIVE_SMP is not set; skipping");
        return;
    };
    let out = std::env::var("ZAUN_SOAK_OUT").unwrap_or_default();
    assert!(passed, "the soak found failures: see {out}/summary.md");
}
