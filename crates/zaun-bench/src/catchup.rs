//! Catch-up: offline members reconnect one by one and `sync.resume` (§10.3).

use crate::Result;
use crate::report::{Report, kib, per, secs, us};
use crate::sim::{RECONNECT_GAP_MS, Sim};
use crate::stats::Samples;
use crate::timer::Stopwatch;

/// Reconnects each of `members` in turn, lets it page through what it missed, and takes it
/// offline again. Rows go under `phase`.
///
/// # Errors
/// Any protocol or engine failure.
pub fn run(sim: &mut Sim, members: &[usize], phase: &str, report: &mut Report) -> Result<()> {
    sim.take_meter();
    let mut cost = Samples::default();
    let mut applied: Vec<u64> = Vec::with_capacity(members.len());
    let sw = Stopwatch::start();
    for &i in members {
        sim.nodes[i].messages = 0;
        sim.clock.advance(RECONNECT_GAP_MS);
        let before = sim.meter.total;
        sim.reconnect(i)?;
        let d = sim.meter.total.since(before);
        cost.add(d.ns, d.msgs, d.bytes);
        applied.push(sim.nodes[i].messages);
        sim.disconnect(i);
    }
    let wall = sw.ns();
    let m = sim.take_meter();
    let n = members.len() as u64;
    report.row(phase, "members caught up", n.to_string());
    report.latency(
        phase,
        "engine time per member (hello + resume pages)",
        &cost,
    );
    report.row(phase, "msgs emitted per member", per(cost.msgs, n));
    report.row(
        phase,
        "bytes emitted per member",
        kib(cost.bytes / n.max(1)),
    );
    report.row(
        phase,
        "message.created applied per member: min / max",
        format!(
            "{} / {}",
            applied.iter().min().unwrap_or(&0),
            applied.iter().max().unwrap_or(&0)
        ),
    );
    report.row(
        phase,
        "sync.resume calls per member",
        per(m.of("sync.resume").count(), n),
    );
    report.latency(phase, "handle(sync.resume)", &m.of("sync.resume"));
    report.row(phase, "wall time, all members in sequence", secs(wall));
    report.row(phase, "engine time, all members", secs(m.total.ns));
    report.row(
        phase,
        "mean wall per member (incl. client)",
        us(wall / n.max(1)),
    );
    report.resources(phase, sim);
    Ok(())
}
