//! Engine benchmarks (ADR-0015): communities of 10 to 10 000 members, simulated in-process
//! over `MemoryTransport` with the protocol crate's sans-IO `client::Session` per member.
//! No network is used.
//!
//! ```text
//! cargo run --release -p zaun-bench -- <scenario> <members> [posts]
//!   scenario: setup | fanout | catchup | fanout-all | all | store   (default: all 10)
//!   posts:    messages posted in each fan-out phase (in `store`: the seed) (default: 100)
//! ```
//!
//! `fanout` runs with `K = min(N, 100)` members online; `catchup` adds the other `N - K`
//! members reconnecting and resuming after the posts; `fanout-all` runs with all `N` online,
//! first all viewing the posting channel, then only one in ten (the others get digests and
//! catch up when they view it, §10.5);
//! `all` runs fan-out, catch-up and fan-out-all in one process. `store` posts `posts` messages
//! within an hour from a few members, pages back through them and restarts the engine.

mod catchup;
mod connect;
mod fanout;
mod node;
mod online;
mod proc;
mod profile;
mod report;
mod route;
mod setup;
mod sim;
mod stats;
mod store;
#[cfg(test)]
mod tests;
mod tiers;
mod timer;

use online::View;
use report::{Report, kib, per, secs};
use sim::Sim;
use timer::Stopwatch;

/// Errors end the run with a message; the benchmark has no recovery.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Members online in the `fanout` phase at most (ADR-0015: ≤ 100 active).
const ACTIVE_MAX: usize = 100;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenario = args.first().map_or("all", String::as_str);
    let members = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(10);
    let posts = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(100);
    match run(scenario, members, posts, ACTIVE_MAX) {
        Ok(table) => {
            println!("{table}");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("zaun-bench: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(scenario: &str, n: usize, posts: usize, active_max: usize) -> Result<String> {
    if !matches!(
        scenario,
        "setup" | "fanout" | "catchup" | "fanout-all" | "all" | "store"
    ) || n == 0
    {
        return Err(
            "usage: zaun-bench <setup|fanout|catchup|fanout-all|all|store> <members> [posts]"
                .into(),
        );
    }
    let mut report = Report::default();
    let mut sim = Sim::new()?;
    let setup_refused = setup_phase(&mut sim, n, &mut report)?;
    let members: Vec<usize> = (1..=n).collect();
    let k = n.min(active_max).max(1);
    if matches!(scenario, "fanout" | "catchup" | "all") {
        fanout::run(
            &mut sim,
            &members[..k],
            posts,
            "fanout K",
            View::All,
            &mut report,
        )?;
    }
    if matches!(scenario, "catchup" | "all") && n > k {
        catchup::run(&mut sim, &members[k..], "catchup", &mut report)?;
    }
    if matches!(scenario, "fanout-all" | "all") {
        fanout::run(
            &mut sim,
            &members,
            posts,
            "fanout all N",
            View::All,
            &mut report,
        )?;
        fanout::run(
            &mut sim,
            &members,
            posts,
            "fanout all N, 10 % view",
            View::Tenth,
            &mut report,
        )?;
    }
    if scenario == "store" {
        store::run(&mut sim, &members, posts, &mut report)?;
    }
    profile::run(&sim, &mut report)?;
    let anomalies: u64 = sim.nodes.iter().map(|x| x.anomalies).sum();
    report.row(
        "end",
        "client anomalies (errors, give-ups)",
        anomalies.to_string(),
    );
    let retries: u64 = sim.nodes.iter().map(|x| x.retries).sum();
    report.row(
        "end",
        "rate-limited requests after setup",
        (retries - setup_refused).to_string(),
    );
    report.row(
        "end",
        "engine diagnostics",
        sim.engine.take_diagnostics().len().to_string(),
    );
    Ok(format!(
        "## zaun-bench `{scenario}` N = {n}, M = {posts}\n\nCPU: {}\nload average at end: {}\n\n{}",
        proc::cpu_model(),
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim(),
        report.markdown()
    ))
}

fn setup_phase(sim: &mut Sim, n: usize, report: &mut Report) -> Result<u64> {
    let sw = Stopwatch::start();
    let start = sim.now();
    let invite = setup::create(sim)?;
    let refused = setup::admit(sim, &invite, n)?;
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
