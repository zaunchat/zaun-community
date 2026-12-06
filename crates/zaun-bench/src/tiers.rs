//! Tiered push (§10.5) in a fan-out where only some members view the posting channel: the
//! others got `channel.activity` digests, and each catches up with `sync.events` once it
//! views the channel.

use crate::Result;
use crate::report::{Report, per, us};
use crate::setup::send;
use crate::sim::Sim;
use crate::stats::Samples;

/// Members that view the channel per simulated second: their `sync.events` stay below the
/// host-wide `sync` limit (300 per second, §12).
const VIEWS_PER_S: u64 = 100;

/// Reports the digests the members of `active` outside `viewers` got over `posts` posts,
/// then has each of them view the posting channel and checks it caught up to its head.
///
/// # Errors
/// Any protocol or engine failure.
pub fn run(
    sim: &mut Sim,
    active: &[usize],
    viewers: &[usize],
    posts: usize,
    phase: &str,
    report: &mut Report,
) -> Result<()> {
    let general = sim.general.ok_or("no channel")?;
    let others: Vec<usize> = active
        .iter()
        .copied()
        .filter(|i| !viewers.contains(i))
        .collect();
    report.row(
        phase,
        "members viewing the posting channel / online",
        format!("{} / {}", viewers.len(), active.len()),
    );
    let digests: u64 = others.iter().map(|&i| sim.nodes[i].digests).sum();
    report.row(
        phase,
        "channel.activity per non-viewer per post",
        per(digests, others.len() as u64 * posts as u64),
    );
    let head = viewers
        .first()
        .and_then(|&i| sim.nodes[i].session.as_ref())
        .and_then(|s| s.cursors().channel(&general))
        .ok_or("no viewer cursor")?;
    sim.take_meter();
    let mut cost = Samples::default();
    let (mut at_head, mut applied) = (0, Vec::with_capacity(others.len()));
    for &i in &others {
        sim.clock.advance(1_000 / VIEWS_PER_S);
        sim.nodes[i].messages = 0;
        let before = sim.meter.total;
        send(sim, i, |s, now| s.set_viewing(Some(general), now))?;
        let d = sim.meter.total.since(before);
        cost.add(d.ns, d.msgs, d.bytes);
        applied.push(sim.nodes[i].messages);
        let cursor = sim.nodes[i]
            .session
            .as_ref()
            .and_then(|s| s.cursors().channel(&general));
        if cursor == Some(head) {
            at_head += 1;
        }
    }
    let m = sim.take_meter();
    report.row(
        phase,
        "non-viewers at the channel head after viewing it",
        format!("{at_head} / {}", others.len()),
    );
    report.row(
        phase,
        "message.created fetched per non-viewer on view: min / max",
        format!(
            "{} / {}",
            applied.iter().min().unwrap_or(&0),
            applied.iter().max().unwrap_or(&0)
        ),
    );
    report.row(
        phase,
        "sync.events per non-viewer on view",
        per(m.of("sync.events").count(), others.len() as u64),
    );
    report.row(
        phase,
        "RATE_LIMITED responses while viewing",
        m.rate_limited.to_string(),
    );
    let mean = cost.total_ns().checked_div(cost.count()).unwrap_or(0);
    report.row(phase, "engine time per view catch-up (mean)", us(mean));
    Ok(())
}
