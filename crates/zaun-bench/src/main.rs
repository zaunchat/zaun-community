//! Engine benchmarks (ADR-0015): communities of 10 to 10 000 members, simulated in-process
//! over `MemoryTransport` with the protocol crate's sans-IO `client::Session` per member.
//! No network is used.
//!
//! ```text
//! cargo run --release -p zaun-bench -- <scenario> <members> [posts]
//!   scenario: setup | fanout | catchup | fanout-all | all | store | search | coldstart
//!             | messages
//!             (default: all 10)
//!   posts:    messages posted in each fan-out phase (in `store`: the seed; in `search`: the
//!             messages loaded into the searched history) (default: 100)
//! ```
//!
//! `fanout` runs with `K = min(N, 100)` members online; `catchup` adds the other `N - K`
//! members reconnecting and resuming after the posts; `fanout-all` runs with all `N` online,
//! first all viewing the posting channel, then only one in ten (the others get digests and
//! catch up when they view it, §10.5);
//! `all` runs fan-out, catch-up and fan-out-all in one process. `store` posts `posts` messages
//! within an hour from a few members, pages back through them and restarts the engine.
//! `search` measures `message.send` with and without the search index, loads `posts` messages
//! straight into `host.db`, reports the index's size and times typical searches.
//! `coldstart` admits `min(N - 1, 500)` members over the protocol (online, bar the measured
//! one), writes the rest into `host.db`, makes `posts` text channels (default 100) with
//! history, and measures one member's first load after an app restart step by step.
//! `messages` brings all `N` members online viewing one channel, posts `posts` messages at 50
//! a second from up to 20 of them in turn, then times each message action (reactions, edits,
//! deletes, typing, history pages) with what its answer and pushes take.

use crate::prelude::*;

mod measure;
mod prelude;
mod scenario;
mod simulation;
#[cfg(test)]
mod tests;

use scenario::{catchup, coldstart, fanout, messages, search, store};
use simulation::online::View;

/// Errors end the run with a message; the benchmark has no recovery.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Members online in the `fanout` phase at most (ADR-0015: ≤ 100 active).
const ACTIVE_MAX: usize = 100;
/// Members admitted over the protocol (and online) in `coldstart` at most.
const COLD_ADMITTED_MAX: usize = 500;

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
        "setup"
            | "fanout"
            | "catchup"
            | "fanout-all"
            | "all"
            | "store"
            | "search"
            | "coldstart"
            | "messages"
    ) || n == 0
    {
        return Err(
            "usage: zaun-bench <setup|fanout|catchup|fanout-all|all|store|search|coldstart|messages> <members> [posts]"
                .into(),
        );
    }
    let mut report = Report::default();
    let mut sim = Sim::new()?;
    if scenario == "coldstart" {
        let admitted = n.saturating_sub(1).clamp(1, COLD_ADMITTED_MAX);
        scenario::setup::run(&mut sim, admitted, &mut report)?;
        let members: Vec<usize> = (1..=admitted).collect();
        let synthetic = n.saturating_sub(1 + admitted);
        coldstart::run(&mut sim, &members, synthetic, posts, &mut report)?;
        return Ok(format!(
            "## zaun-bench `coldstart` N = {n}, channels = {posts}\n\nCPU: {}\n\n{}",
            measure::process::cpu_model(),
            report.markdown()
        ));
    }
    let setup_refused = scenario::setup::run(&mut sim, n, &mut report)?;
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
    if scenario == "messages" {
        messages::run(&mut sim, &members, posts, &mut report)?;
    }
    if scenario == "search" {
        search::run(&mut sim, &members, posts, &mut report)?;
    }
    measure::profile::run(&sim, &mut report)?;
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
        measure::process::cpu_model(),
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim(),
        report.markdown()
    ))
}
