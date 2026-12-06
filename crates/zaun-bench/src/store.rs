//! A large store: a busy channel's messages within the hour the outbox keeps them, then a
//! member paging back through the whole history, then a host restart on that database.

use zaun_community_engine::conn::ACTIVE_MS;
use zaun_community_protocol::command::message;

use crate::Result;
use crate::online::{View, bring_online, poll, post_after};
use crate::report::{Report, secs, us};
use crate::setup::send;
use crate::sim::Sim;
use crate::stats::Samples;
use crate::timer::Stopwatch;

/// Members posting in turn during the seed.
const POSTERS_MAX: usize = 25;
/// Simulated time between two posts of the seed, ms: 40 messages a second, under the
/// channel's message limit (§12), so that 100 000 messages fit in the outbox's hour.
const SEED_GAP_MS: u64 = 25;
/// Messages per `message.history` page (the protocol's maximum).
const PAGE: u32 = 100;
/// Simulated time between two history pages, ms: within the member's history limit.
const PAGE_GAP_MS: u64 = 2_000;

/// Posts `messages` from up to [`POSTERS_MAX`] online members in turn, pages back through
/// the channel from one of them, then restarts the engine. Rows go under `seed`, `history`
/// and `restart`.
///
/// # Errors
/// Any protocol or engine failure.
pub fn run(sim: &mut Sim, members: &[usize], messages: usize, report: &mut Report) -> Result<()> {
    let posters = &members[..members.len().min(POSTERS_MAX)];
    sim.clock.advance(ACTIVE_MS + 60_000);
    sim.tick();
    bring_online(sim, posters, posters[0], View::All)?;
    sim.take_meter();
    seed(sim, posters, messages, report)?;
    history(sim, posters[0], report)?;
    restart(sim, report)
}

fn seed(sim: &mut Sim, posters: &[usize], messages: usize, report: &mut Report) -> Result<()> {
    let tenth = (messages / 10).max(1);
    let (mut first, mut last) = (Samples::default(), Samples::default());
    let sw = Stopwatch::start();
    for p in 0..messages {
        let poster = posters[p % posters.len()];
        let before = sim.meter.total;
        post_after(sim, poster, p, SEED_GAP_MS)?;
        if p % 10 == 9 {
            poll(sim, posters);
        }
        let d = sim.meter.total.since(before);
        if p < tenth {
            first.add(d.ns, d.msgs, d.bytes);
        } else if p >= messages - tenth {
            last.add(d.ns, d.msgs, d.bytes);
        }
    }
    let wall = sw.ns();
    let m = sim.take_meter();
    report.row("seed", "messages posted", messages.to_string());
    report.row("seed", "posters online", posters.len().to_string());
    report.row("seed", "wall time", secs(wall));
    report.latency("seed", "handle(message.send)", &m.of("message.send"));
    report.latency("seed", "handle(sync.ack)", &m.of("sync.ack"));
    report.latency("seed", "engine time per post, first tenth", &first);
    report.latency("seed", "engine time per post, last tenth", &last);
    report.row("seed", "RATE_LIMITED responses", m.rate_limited.to_string());
    report.resources("seed", sim);
    Ok(())
}

fn history(sim: &mut Sim, reader: usize, report: &mut Report) -> Result<()> {
    let (c, ch) = (sim.community, sim.general);
    let mut before = None;
    let (mut pages, mut read) = (0u64, 0u64);
    let sw = Stopwatch::start();
    loop {
        sim.clock.advance(PAGE_GAP_MS);
        let body = message::History {
            before,
            after: None,
            limit: PAGE,
        };
        let rid = send(sim, reader, |s, now| s.send(&body, c, ch, now))?;
        let page = sim
            .response(reader, rid)?
            .decode::<message::History>()
            .map_err(|e| format!("message.history: {e:?}"))?;
        pages += 1;
        read += page.messages.len() as u64;
        before = page.messages.first().map(|m| m.sequence);
        if !page.has_more || before.is_none() {
            break;
        }
    }
    let wall = sw.ns();
    let m = sim.take_meter();
    let h = m.of("message.history");
    report.row(
        "history",
        "pages / messages read",
        format!("{pages} / {read}"),
    );
    report.latency("history", "handle(message.history)", &h);
    report.row(
        "history",
        "engine time per message read",
        us(h.total_ns() / read.max(1)),
    );
    report.row("history", "wall time, whole channel", secs(wall));
    Ok(())
}

fn restart(sim: &mut Sim, report: &mut Report) -> Result<()> {
    let ns = sim.restart()?;
    report.row("restart", "Engine::open on this host.db", us(ns));
    let sw = Stopwatch::start();
    sim.tick();
    report.row("restart", "first tick after open", us(sw.ns()));
    report.resources("restart", sim);
    Ok(())
}
