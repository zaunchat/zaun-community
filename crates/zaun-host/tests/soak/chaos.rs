//! The chaos schedule (seeded): graceful restarts, crashes, a self-update, network cuts to the
//! relay (everyone's, or one client's), a relay restart, clients asleep, a skewed clock, forced
//! ratchet desyncs (when enabled), and giveaways that must end across all of it.

use std::path::Path;

use super::host::Stop;
use super::util::{Rng, now_ms};
use super::world::World;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chaos {
    Update,
    Restart,
    Crash,
    /// Every participant's network to the relay is cut for this many seconds.
    BlipAll(u64),
    /// One client's network is cut.
    BlipOne(u64),
    RelayRestart,
    /// One client sleeps (closed) this many seconds.
    Sleep(u64),
    /// One client's clock goes off by this many seconds (either way), for three minutes.
    Skew(i64),
    Unskew,
    /// One client's SimpleX store is rolled back to an earlier copy: its ratchets desync.
    Desync,
    /// Snapshot for a later desync.
    Snapshot,
    Giveaway(u64),
    /// A two-second hiccup: every open connection to the relay is reset at once.
    Reset,
}

/// When (ms after the workload starts) each step happens.
pub fn schedule(
    secs: u64,
    rng: &mut Rng,
    update: bool,
    desync: bool,
    relay: bool,
) -> Vec<(u64, Chaos)> {
    let total = secs * 1000;
    let mut out = Vec::new();
    // The last stretch is calm, for the final checks to settle.
    let end = total * 82 / 100;
    let mut at = total * 6 / 100;
    if update {
        out.push((at, Chaos::Update));
        at += 45_000;
    }
    out.push((at + 5_000, Chaos::Giveaway(90)));
    let mut kinds = vec![
        Chaos::Restart,
        Chaos::BlipAll(rng.range(10, 25)),
        Chaos::Crash,
        Chaos::Sleep(rng.range(30, 75)),
        Chaos::BlipOne(rng.range(15, 40)),
        Chaos::Skew(if rng.chance(0.5) { 1 } else { -1 } * rng.range(30, 120) as i64),
        Chaos::Reset,
    ];
    if relay {
        kinds.push(Chaos::RelayRestart);
    }
    if desync {
        kinds.push(Chaos::Desync);
    }
    // Every kind once first, in a seeded order, then drawn at random.
    for i in (1..kinds.len()).rev() {
        kinds.swap(i, rng.below(i + 1));
    }
    let gap = if secs <= 900 { 40_000 } else { 120_000 };
    let mut first = kinds.clone().into_iter();
    let mut giveaway_due = total * 50 / 100;
    while at + gap < end {
        at += gap / 2 + rng.range(0, gap);
        if at >= end {
            break;
        }
        let kind = first.next().unwrap_or_else(|| {
            let k = *rng.pick(&kinds);
            match k {
                Chaos::BlipAll(_) => Chaos::BlipAll(rng.range(10, 25)),
                Chaos::Sleep(_) => Chaos::Sleep(rng.range(30, 120)),
                Chaos::BlipOne(_) => Chaos::BlipOne(rng.range(15, 60)),
                other => other,
            }
        });
        if kind == Chaos::Desync {
            out.push((at.saturating_sub(gap / 3), Chaos::Snapshot));
        }
        out.push((at, kind));
        if let Chaos::Skew(_) = kind {
            out.push((at + 180_000, Chaos::Unskew));
        }
        if at > giveaway_due {
            out.push((at + 10_000, Chaos::Giveaway(120)));
            giveaway_due = u64::MAX;
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let dest = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &dest);
        } else {
            std::fs::copy(&p, &dest).unwrap();
        }
    }
}

impl World {
    /// A core client other than the owner (whose view the deletion checks use).
    fn victim(&mut self) -> usize {
        let n = self.cfg.clients;
        1 + self.rng.below(n - 1)
    }

    pub fn chaos(&mut self, c: Chaos) {
        match c {
            Chaos::Update => self.self_update(),
            Chaos::Restart | Chaos::Crash => {
                let (how, what) = if c == Chaos::Restart {
                    (Stop::Term, "graceful restart (SIGTERM)")
                } else {
                    (Stop::Kill, "crash (SIGKILL)")
                };
                self.check_logs();
                self.event(format!("{what} of the host"));
                self.host.stop(how);
                self.host_up = false;
                let down = self.rng.range(2_000, 12_000);
                self.idle(down);
                self.start_host(what);
                self.disrupted(what, true);
            }
            Chaos::BlipAll(secs) => {
                self.event(format!("network cut to the relay for everyone, {secs} s"));
                self.host_proxy.cut();
                for m in &self.members {
                    m.proxy.cut();
                }
                self.idle(secs * 1000);
                self.host_proxy.restore();
                for m in &self.members {
                    m.proxy.restore();
                }
                self.disrupted("network cut (everyone)", false);
            }
            Chaos::Reset => {
                self.event("every relay connection reset once");
                self.host_proxy.reset();
                for m in &self.members {
                    m.proxy.reset();
                }
                self.disrupted("connection reset", false);
            }
            Chaos::BlipOne(secs) => {
                let v = self.victim();
                let name = self.members[v].name;
                self.event(format!("network cut to the relay for {name}, {secs} s"));
                self.members[v].proxy.cut();
                self.idle(secs * 1000);
                self.members[v].proxy.restore();
                self.disrupted(&format!("network cut ({name})"), false);
            }
            Chaos::RelayRestart => {
                let Some(script) = self.cfg.smp_script.clone() else {
                    return;
                };
                self.event("relay (smp-server) restart");
                let stop = std::process::Command::new(&script).arg("stop").output();
                self.idle(4_000);
                let start = std::process::Command::new(&script).arg("start").output();
                match (stop, start) {
                    (Ok(_), Ok(o)) if o.status.success() => {}
                    (a, b) => self.f.fail(
                        "soak.harness",
                        format!("relay restart: stop {a:?}, start {b:?}"),
                    ),
                }
                self.disrupted("relay restart", false);
            }
            Chaos::Sleep(secs) => {
                let v = self.victim();
                let name = self.members[v].name;
                self.event(format!("{name} sleeps {secs} s"));
                self.members[v].sleep();
                self.idle(secs * 1000);
                self.members[v].wake();
                self.event(format!("{name} wakes"));
                self.disrupted(&format!("{name} slept"), false);
            }
            Chaos::Skew(s) => {
                let v = self.victim();
                self.members[v].peer.skew_ms = s * 1000;
                let name = self.members[v].name;
                self.event(format!("{name}'s clock is off by {s} s"));
            }
            Chaos::Unskew => {
                for m in &mut self.members {
                    m.peer.skew_ms = 0;
                }
                self.event("clocks right again");
            }
            Chaos::Snapshot => {
                let name = self.members[1].name;
                self.members[1].sleep();
                let dir = self.members[1].store_dir();
                copy_dir(&dir, &dir.with_extension("snapshot"));
                self.members[1].wake();
                self.event(format!("{name}'s store copied (for a later desync)"));
            }
            Chaos::Desync => {
                let name = self.members[1].name;
                let dir = self.members[1].store_dir();
                let snap = dir.with_extension("snapshot");
                if !snap.exists() {
                    return;
                }
                self.event(format!(
                    "{name}'s store rolled back to the earlier copy (ratchet desync)"
                ));
                self.members[1].sleep();
                copy_dir(&snap, &dir);
                self.members[1].wake();
                self.disrupted_one(&format!("ratchet desync ({name})"), 1);
            }
            Chaos::Giveaway(secs) => self.start_giveaway(secs),
        }
        let _ = now_ms();
    }
}
