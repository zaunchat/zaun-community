//! Setup: creating the community and admitting `n` members by invitation redemption, with
//! the setup rows of the report.

use crate::prelude::*;

use crate::simulation::setup::{admit, create};

/// Runs the setup phase; returns the joins refused by rate limits (and retried).
///
/// # Errors
/// A failed engine call or client step.
pub(crate) fn run(sim: &mut Sim, n: usize, report: &mut Report) -> Result<u64> {
    let sw = Stopwatch::start();
    let start = sim.now();
    let invite = create(sim)?;
    let refused = admit(sim, &invite, n)?;
    let wall = sw.ns();
    let m = sim.take_meter();
    let redeem = m.of("invite.redeem");
    report.row(
        "setup",
        "members admitted (invite.redeem over the protocol)",
        n.to_string(),
    );
    report.row("setup", "wall time (engine + client crypto)", secs(wall));
    report.row("setup", "engine time", secs(m.total.ns));
    report.latency("setup", "handle(invite.redeem)", &redeem);
    let hello = m.of("session.hello");
    report.latency("setup", "handle(session.hello)", &hello);
    report.row(
        "setup",
        "session.welcome: transport msgs / bytes per hello",
        format!(
            "{} / {}",
            per(hello.msgs, hello.count()),
            hello.bytes.checked_div(hello.count()).unwrap_or(0)
        ),
    );
    report.row(
        "setup",
        "invite.redeem response (+ events to online members): msgs / bytes per call",
        format!(
            "{} / {}",
            per(redeem.msgs, redeem.count()),
            redeem.bytes.checked_div(redeem.count()).unwrap_or(0)
        ),
    );
    report.row(
        "setup",
        "msgs emitted per join",
        per(m.total.msgs, n as u64),
    );
    report.row(
        "setup",
        "bytes emitted per join",
        kib(m.total.bytes / n as u64),
    );
    report.row(
        "setup",
        "msgs to offline members (dropped)",
        m.undelivered.to_string(),
    );
    #[allow(clippy::cast_precision_loss)]
    let hours = sim.now().saturating_sub(start) as f64 / 3_600_000.0;
    report.row(
        "setup",
        "joins refused by rate limits (retried) / simulated time",
        format!("{refused} / {hours:.1} h"),
    );
    report.resources("setup", sim);
    Ok(refused)
}
