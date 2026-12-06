//! Fan-out: one member posts while `K` members are online, acking as clients do (§10.5),
//! with everyone or one in ten viewing the posting channel.

use crate::prelude::*;

use zaun_community_engine::conn::ACTIVE_MS;

use crate::measure::process;
use crate::simulation::online::{View, bring_online, poll, post};

/// Makes every member inactive, brings `active` online (each resumes and says what it views,
/// as `view` says), then `posts` messages from `active[0]`. Rows go under `phase`.
///
/// # Errors
/// Any protocol or engine failure.
pub fn run(
    sim: &mut Sim,
    active: &[usize],
    posts: usize,
    phase: &str,
    view: View,
    report: &mut Report,
) -> Result<()> {
    let poster = *active.first().ok_or("no active members")?;
    sim.clock.advance(ACTIVE_MS + 60_000);
    sim.tick();
    let (online_ns, online_engine) = bring_online(sim, active, poster, view)?;
    sim.take_meter();
    report.row(phase, "members online (K)", active.len().to_string());
    report.row(
        phase,
        "bring K online (hello + resume each): wall / engine",
        format!("{} / {}", secs(online_ns), secs(online_engine)),
    );
    for &i in active {
        sim.nodes[i].messages = 0;
        sim.nodes[i].digests = 0;
    }
    let work0 = sim.engine.work();
    let cpu0 = process::usage().cpu_ns;
    let sw = Stopwatch::start();
    for p in 0..posts {
        post(sim, poster, p)?;
        if p % 10 == 9 {
            poll(sim, active);
        }
    }
    let wall = sw.ns();
    let cpu = process::usage().cpu_ns.saturating_sub(cpu0);
    let m = sim.take_meter();
    let work = sim.engine.work();
    let send = m.of("message.send");
    let ack = m.of("sync.ack");
    let n = posts as u64;
    report.row(phase, "posts (M)", posts.to_string());
    report.latency(phase, "handle(message.send) incl. distributor", &send);
    report.latency(phase, "handle(sync.ack)", &ack);
    report.latency(phase, "tick", &m.tick);
    report.row(
        phase,
        "engine time per post, all inputs (send + acks + ticks)",
        us(m.total.ns / n.max(1)),
    );
    report.row(
        phase,
        "process CPU per post (engine + simulated clients)",
        us(cpu / n.max(1)),
    );
    report.row(phase, "phase wall time", secs(wall));
    report.row(
        phase,
        "connections visited / queues flushed / timers run, per post",
        format!(
            "{} / {} / {}",
            per(work.visits - work0.visits, n),
            per(work.flushes - work0.flushes, n),
            per(work.timers - work0.timers, n)
        ),
    );
    report.row(
        phase,
        "msgs emitted per post by message.send",
        per(send.msgs, n),
    );
    report.row(
        phase,
        "bytes emitted per post by message.send",
        kib(send.bytes / n.max(1)),
    );
    report.row(
        phase,
        "msgs emitted per post, all (incl. ack replies)",
        per(m.total.msgs, n),
    );
    report.row(
        phase,
        "bytes emitted per post, all",
        kib(m.total.bytes / n.max(1)),
    );
    report.row(
        phase,
        "client msgs to host per post (acks + send)",
        per(m.inbound_msgs, n),
    );
    let viewers: Vec<usize> = (0..active.len())
        .filter(|k| view.views(*k))
        .map(|k| active[k])
        .collect();
    let delivered: u64 = viewers.iter().map(|&i| sim.nodes[i].messages).sum();
    report.row(
        phase,
        "delivered message.created / expected (viewers x M)",
        format!("{delivered} / {}", viewers.len() as u64 * n),
    );
    let got = viewers.iter().map(|&i| sim.nodes[i].messages);
    let (low, high) = (got.clone().min().unwrap_or(0), got.max().unwrap_or(0));
    report.row(
        phase,
        "message.created per viewer: min / max",
        format!("{low} / {high}"),
    );
    report.row(
        phase,
        "RATE_LIMITED responses (incl. to sync.ack)",
        m.rate_limited.to_string(),
    );
    let gaps: u64 = active.iter().map(|&i| sim.nodes[i].gaps).sum();
    report.row(phase, "client gaps detected", gaps.to_string());
    if view != View::All {
        crate::scenario::tiers::run(sim, active, &viewers, posts, phase, report)?;
    }
    report.resources(phase, sim);
    Ok(())
}
