//! Bringing members online for a fan-out, posting, and running the sessions' timers.

use crate::prelude::*;

use zaun_community_protocol::command::message;

use crate::simulation::harness::RECONNECT_GAP_MS;
use crate::simulation::setup::send;

/// Simulated time between posts, ms.
const POST_GAP_MS: u64 = 1_000;

/// Members come online in this many groups, one unmeasured warm-up post apart, so that
/// their acks (one per 16 frames, §10.5) are spread over consecutive posts instead of all
/// falling on the same one, as they would for clients that came online at different times.
const ACK_PHASES: usize = 16;

/// Which online members view the channel the posts go to (`signal.presence { viewing }`,
/// §10.5); the others view no channel, which the host treats as viewing another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Everyone: every post goes to everyone in full, as before tiered push.
    All,
    /// Every tenth member (the poster first): the others get `channel.activity` digests.
    Tenth,
}

impl View {
    /// Whether the `k`-th online member views the posting channel.
    #[must_use]
    pub const fn views(self, k: usize) -> bool {
        match self {
            Self::All => true,
            Self::Tenth => k.is_multiple_of(10),
        }
    }
}

/// Reconnects `active` (each resumes and says what it views) in [`ACK_PHASES`] groups;
/// returns the wall and engine time of the reconnections alone, without the warm-up posts.
pub fn bring_online(
    sim: &mut Sim,
    active: &[usize],
    poster: usize,
    view: View,
) -> Result<(u64, u64)> {
    let (mut wall, mut engine) = (0, 0);
    let size = active.len().div_ceil(ACK_PHASES).max(1);
    for (g, group) in active.chunks(size).enumerate() {
        if g > 0 {
            post(sim, poster, 90_000 + g)?;
        }
        let before = sim.meter.total;
        let sw = Stopwatch::start();
        for (k, &i) in group.iter().enumerate() {
            sim.clock.advance(RECONNECT_GAP_MS);
            sim.reconnect(i)?;
            let channel = sim.general.filter(|_| view.views(g * size + k));
            send(sim, i, |s, now| s.set_viewing(channel, now))?;
            sim.retry_refused(i)?;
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
        sticker_ids: Vec::new(),
        flags: None,
        content: format!(
            "bench {p:05}: the quick brown fox jumps over the lazy dog; \
             pack my box with five dozen liquor jugs."
        ),
        reply_to: None,
        mentions: None,
        attachments: Vec::new(),
        embeds: Vec::new(),
        sealed: None,
    };
    let (c, ch) = (sim.community, sim.general);
    send(sim, poster, |s, now| s.send(&body, c, ch, now))?;
    sim.tick();
    sim.pump();
    Ok(())
}

/// Runs the online sessions' timers (acks 15 s after a frame, retries) and routes the result.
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
