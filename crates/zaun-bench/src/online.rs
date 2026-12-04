//! Bringing members online for a fan-out, posting, and running the sessions' timers.

use zaun_community_protocol::command::message;

use crate::Result;
use crate::setup::send;
use crate::sim::{RECONNECT_GAP_MS, Sim};
use crate::timer::Stopwatch;

/// Simulated time between posts, ms.
const POST_GAP_MS: u64 = 1_000;

/// Members come online in this many groups, one unmeasured warm-up post apart, so that
/// their acks (one per 8 frames, §10.5) are spread over consecutive posts instead of all
/// falling on the same one, as they would for clients that came online at different times.
const ACK_PHASES: usize = 8;

/// Reconnects `active` (each resumes) in [`ACK_PHASES`] groups; returns the wall and engine
/// time of the reconnections alone, without the warm-up posts.
pub fn bring_online(sim: &mut Sim, active: &[usize], poster: usize) -> Result<(u64, u64)> {
    let (mut wall, mut engine) = (0, 0);
    let size = active.len().div_ceil(ACK_PHASES).max(1);
    for (g, group) in active.chunks(size).enumerate() {
        if g > 0 {
            post(sim, poster, 90_000 + g)?;
        }
        let before = sim.meter.total;
        let sw = Stopwatch::start();
        for &i in group {
            sim.clock.advance(RECONNECT_GAP_MS);
            sim.reconnect(i)?;
        }
        wall += sw.ns();
        engine += sim.meter.total.since(before).ns;
    }
    Ok((wall, engine))
}

/// Posts message number `p` from `poster` one simulated second after the previous one,
/// routes everything, and ticks.
pub fn post(sim: &mut Sim, poster: usize, p: usize) -> Result<()> {
    post_after(sim, poster, p, POST_GAP_MS)
}

/// [`post`] `gap_ms` simulated milliseconds after the previous one.
pub fn post_after(sim: &mut Sim, poster: usize, p: usize, gap_ms: u64) -> Result<()> {
    sim.clock.advance(gap_ms);
    let body = message::Send {
        components: Vec::new(),
        flags: None,
        content: format!(
            "bench {p:05}: the quick brown fox jumps over the lazy dog; \
             pack my box with five dozen liquor jugs."
        ),
        reply_to: None,
        mentions: None,
        attachments: Vec::new(),
        embeds: Vec::new(),
    };
    let (c, ch) = (sim.community, sim.general);
    send(sim, poster, |s, now| s.send(&body, c, ch, now))?;
    sim.tick();
    sim.pump();
    Ok(())
}

/// Runs the online sessions' timers (acks after 30 s, retries) and routes the result.
pub fn poll(sim: &mut Sim, active: &[usize]) {
    let now = sim.now();
    for &i in active {
        if let Some(s) = sim.nodes[i].session.as_mut() {
            let events = s.poll_timeouts(now);
            sim.nodes[i].observe(events, now);
            sim.mark(i);
        }
    }
    sim.pump();
}
