//! What members feel, engine side: a busy channel (many posters, 50 posts a second), then each
//! message action a member takes in it (reactions, edits, deletes, typing, history pages),
//! with the engine time each costs and the transport texts its answer and pushes take.
//!
//! A transport text is one SimpleX message before packing: `zaun-host` packs a connection's
//! texts of one burst together, so texts per answer is an upper bound on the relay round trips
//! a member waits for it.

use crate::prelude::*;

use zaun_community_engine::conn::ACTIVE_MS;
use zaun_community_protocol::command::{message, signal};
use zaun_community_protocol::ids::MessageId;

use crate::measure::process;
use crate::simulation::online::{View, bring_online, poll};
use crate::simulation::setup::send;

/// Members posting in turn in the busy phase, at most.
const POSTERS_MAX: usize = 20;
/// Simulated time between two posts of the busy phase, ms: 50 posts a second.
const BUSY_GAP_MS: u64 = 20;
/// Samples of each action.
const ACTIONS: usize = 30;
/// Messages per history page, as zaun-web asks.
const PAGE: u32 = 50;
/// Simulated time between two actions, ms (under the members' rate limits, §12).
const ACTION_GAP_MS: u64 = 1_100;

/// Brings `active` online (all viewing the channel), posts `posts` messages at 50 a second
/// from up to [`POSTERS_MAX`] of them in turn, then times each action. Rows go under `busy`
/// and `actions`.
///
/// # Errors
/// Any protocol or engine failure.
pub fn run(sim: &mut Sim, active: &[usize], posts: usize, report: &mut Report) -> Result<()> {
    let posters = &active[..active.len().min(POSTERS_MAX)];
    sim.clock.advance(ACTIVE_MS + 60_000);
    sim.tick();
    bring_online(sim, active, posters[0], View::All)?;
    sim.take_meter();
    let ids = busy(sim, active, posters, posts, report)?;
    actions(sim, active, posters, &ids, report)
}

/// One post from `poster`, `gap_ms` after the last; its id.
fn post(sim: &mut Sim, poster: usize, p: usize, gap_ms: u64) -> Result<MessageId> {
    sim.clock.advance(gap_ms);
    let body = message::Send {
        components: Vec::new(),
        sticker_ids: Vec::new(),
        flags: None,
        content: format!(
            "busy {p:05}: the quick brown fox jumps over the lazy dog; \
             pack my box with five dozen liquor jugs."
        ),
        reply_to: None,
        mentions: None,
        attachments: Vec::new(),
        embeds: Vec::new(),
        sealed: None,
    };
    let (c, ch) = (sim.community, sim.general);
    let rid = send(sim, poster, |s, now| s.send(&body, c, ch, now))?;
    sim.tick();
    sim.pump();
    let sent = sim
        .response(poster, rid)?
        .decode::<message::Send>()
        .map_err(|e| format!("message.send: {e:?}"))?;
    Ok(sent.message_id)
}

fn busy(
    sim: &mut Sim,
    active: &[usize],
    posters: &[usize],
    posts: usize,
    report: &mut Report,
) -> Result<Vec<(usize, MessageId)>> {
    let phase = "busy";
    let cpu0 = process::usage().cpu_ns;
    let sw = Stopwatch::start();
    let mut ids = Vec::with_capacity(posts);
    for &i in posters {
        sim.nodes[i].keep_sends = true;
    }
    for p in 0..posts {
        let poster = posters[p % posters.len()];
        ids.push((poster, post(sim, poster, p, BUSY_GAP_MS)?));
        if p % 10 == 9 {
            poll(sim, active);
        }
    }
    let wall = sw.ns();
    let cpu = process::usage().cpu_ns.saturating_sub(cpu0);
    for &i in posters {
        sim.nodes[i].keep_sends = false;
    }
    let m = sim.take_meter();
    let send = m.of("message.send");
    let n = posts as u64;
    let secs_simulated = (posts as u64 * BUSY_GAP_MS).max(1);
    report.row(
        phase,
        "members online, all viewing",
        active.len().to_string(),
    );
    report.row(
        phase,
        "posts / posters / rate",
        format!(
            "{posts} / {} / {} a second",
            posters.len(),
            1_000 / BUSY_GAP_MS
        ),
    );
    report.latency95(phase, "handle(message.send) incl. distributor", &send);
    report.latency95(phase, "handle(sync.ack)", &m.of("sync.ack"));
    report.latency95(phase, "tick", &m.tick);
    report.row(
        phase,
        "engine time per post, all inputs",
        us(m.total.ns / n.max(1)),
    );
    report.row(
        phase,
        "engine busy share at this rate",
        format!(
            "{:.1} %",
            m.total.ns as f64 / (secs_simulated as f64 * 1e6) * 100.0
        ),
    );
    report.row(phase, "process CPU per post", us(cpu / n.max(1)));
    report.row(phase, "wall time", secs(wall));
    report.row(phase, "texts out per post", per(m.total.msgs, n));
    report.row(
        phase,
        "texts to each member per second (one per post: unpacked)",
        format!(
            "{:.1}",
            m.total.msgs as f64 / active.len() as f64 / (secs_simulated as f64 / 1_000.0)
        ),
    );
    let delivered: u64 = active.iter().map(|&i| sim.nodes[i].messages).sum();
    report.row(
        phase,
        "message.created delivered (incl. own echoes)",
        delivered.to_string(),
    );
    report.row(phase, "RATE_LIMITED responses", m.rate_limited.to_string());
    let gaps: u64 = active.iter().map(|&i| sim.nodes[i].gaps).sum();
    report.row(phase, "client gaps detected", gaps.to_string());
    report.resources(phase, sim);
    Ok(ids)
}

fn actions(
    sim: &mut Sim,
    active: &[usize],
    posters: &[usize],
    ids: &[(usize, MessageId)],
    report: &mut Report,
) -> Result<()> {
    let phase = "actions";
    let (c, ch) = (sim.community, sim.general);
    let reader = posters[0];
    let mine: Vec<(usize, MessageId)> = ids.iter().rev().take(ACTIONS).copied().collect();
    for &(author, id) in &mine {
        sim.clock.advance(ACTION_GAP_MS);
        let body = message::ReactionAdd {
            message_id: id,
            emoji: "👍".to_owned(),
        };
        let rid = send(sim, reader, |s, now| s.send(&body, c, ch, now))?;
        sim.response(reader, rid)?;
        sim.clock.advance(ACTION_GAP_MS);
        let body = message::Edit {
            message_id: id,
            content: "edited: the quick brown fox".to_owned(),
            embeds: None,
            components: None,
            mentions: None,
            sealed: None,
        };
        let rid = send(sim, author, |s, now| s.send(&body, c, ch, now))?;
        sim.response(author, rid)?;
    }
    for &(author, id) in mine.iter().take(ACTIONS / 2) {
        sim.clock.advance(ACTION_GAP_MS);
        let body = message::Delete {
            message_id: id,
            reason: None,
        };
        let rid = send(sim, author, |s, now| s.send(&body, c, ch, now))?;
        sim.response(author, rid)?;
    }
    for k in 0..ACTIONS {
        // After the 3 s throttle, so every start goes (§10.5).
        sim.clock.advance(3_100);
        let typist = posters[k % posters.len()];
        let body = signal::Typing {
            channel_id: ch,
            stopped: false,
        };
        send(sim, typist, |s, _| s.send_signal(&body, c, ch))?;
        sim.tick();
        sim.pump();
    }
    let (mut newest, mut older) = (Samples::default(), Samples::default());
    for _ in 0..ACTIONS {
        sim.clock.advance(ACTION_GAP_MS);
        let before_page = sim.meter.total;
        let body = message::History {
            before: None,
            after: None,
            limit: PAGE,
        };
        let rid = send(sim, reader, |s, now| s.send(&body, c, ch, now))?;
        let page = sim
            .response(reader, rid)?
            .decode::<message::History>()
            .map_err(|e| format!("message.history: {e:?}"))?;
        let d = sim.meter.total.since(before_page);
        newest.add(d.ns, d.msgs, d.bytes);
        sim.clock.advance(ACTION_GAP_MS);
        let before_older = sim.meter.total;
        let body = message::History {
            before: page.messages.first().map(|m| m.sequence),
            after: None,
            limit: PAGE,
        };
        let rid = send(sim, reader, |s, now| s.send(&body, c, ch, now))?;
        sim.response(reader, rid)?;
        let d = sim.meter.total.since(before_older);
        older.add(d.ns, d.msgs, d.bytes);
    }
    poll(sim, active);
    let m = sim.take_meter();
    let rows = [
        ("reaction.add", m.of("reaction.add")),
        ("message.edit", m.of("message.edit")),
        ("message.delete", m.of("message.delete")),
        ("signal.typing (+ tick)", m.of("signal.typing")),
        ("message.history newest 50", newest),
        ("message.history older 50", older),
    ];
    for (name, s) in rows {
        report.latency95(phase, name, &s);
        report.row(
            phase,
            &format!("{name}: texts / bytes out per call"),
            format!(
                "{} / {}",
                per(s.msgs, s.count()),
                kib(s.bytes / s.count().max(1))
            ),
        );
    }
    report.row(
        phase,
        "members online (each push goes to all)",
        active.len().to_string(),
    );
    Ok(())
}
