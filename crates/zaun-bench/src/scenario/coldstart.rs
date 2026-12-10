//! Cold start: one member's first load after an app restart in a community of `N` members
//! (`K` of them admitted over the protocol and online, the rest written into `host.db`),
//! `C` text channels with history. Rows per step: sequential exchanges, requests, the host's
//! transport messages and bytes to the member, engine time.

use crate::prelude::*;

use zaun_community_engine::db::{DbError, Writer};
use zaun_community_protocol::command::community;
use zaun_community_protocol::command::signal::{Presence, PresenceStatus};
use zaun_community_protocol::ids::{ChannelId, MemberId};

use crate::scenario::coldstart_load::{Load, Step};
use crate::scenario::coldstart_seed::{self as seed, Rng};
use crate::simulation::online::{View, bring_online};
use crate::simulation::setup::send;

/// Messages in the channel the member opens.
const OPEN_HISTORY: usize = 5_000;
/// Messages in each other channel.
const OTHER_HISTORY: usize = 100;

/// Seeds, brings `online` members online, then measures member `online[0]`'s cold start.
///
/// # Errors
/// Any protocol, engine or SQLite failure.
pub fn run(
    sim: &mut Sim,
    admitted: &[usize],
    synthetic: usize,
    channels: usize,
    report: &mut Report,
) -> Result<()> {
    let general = sim.general.ok_or("no channel")?;
    let mut all_channels = vec![general];
    all_channels.extend(seed::channels(sim, channels.saturating_sub(1))?);
    let fake = seed::members(sim, synthetic)?;
    let real: Vec<MemberId> = admitted
        .iter()
        .filter_map(|&i| sim.nodes[i].binding.map(|b| b.member_id))
        .collect();
    let mut everyone = real.clone();
    everyone.extend(&fake);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (k, ch) in all_channels.iter().enumerate() {
        let n = if k == 0 { OPEN_HISTORY } else { OTHER_HISTORY };
        seed::history(sim, *ch, (&real, &everyone), n, &mut rng)?;
    }
    let (me, others) = admitted.split_first().ok_or("no members")?;
    if !others.is_empty() {
        bring_online(sim, others, others[0], View::Tenth)?;
        let online = Presence {
            status: Some(PresenceStatus::Online),
            ..Presence::default()
        };
        let c = sim.community;
        for &i in others {
            send(sim, i, |s, _| s.send_signal(&online, c, None))?;
        }
        sim.clock.advance(31_000);
        sim.tick();
        sim.pump();
    }
    let pair = held_pair(sim, *me)?;
    let heads = heads(sim, &all_channels)?;
    let members = 1 + real.len() + fake.len();
    report.row(
        "seed",
        "members (admitted + written) / online / channels",
        format!(
            "{members} ({} + {}) / {} / {}",
            real.len() + 1,
            fake.len(),
            others.len(),
            all_channels.len()
        ),
    );
    sim.take_meter();
    let mut load = Load {
        sim: &mut *sim,
        node: *me,
        open: general,
        heads,
        pair: Some(pair),
        steps: Vec::new(),
    };
    let snap_channels = load.connect()?;
    let authors = load.ready()?;
    let listed = load.all_members()?;
    report.row("cold start", "snapshot channels", snap_channels.to_string());
    report.row(
        "cold start",
        "authors on the first history page",
        authors.len().to_string(),
    );
    report.row("cold start", "members listed", listed.to_string());
    rows(report, "cold start, today", &load.steps);
    let Load { heads, pair, .. } = load;
    let mut load = Load {
        sim: &mut *sim,
        node: *me,
        open: general,
        heads,
        pair,
        steps: Vec::new(),
    };
    load.connect()?;
    let loaded = load.lazy_ready()?;
    report.row(
        "cold start",
        "members loaded the lazy way",
        loaded.to_string(),
    );
    rows(report, "cold start, lazy", &load.steps);
    community_change(sim, report)
}

/// The owner creates a role: one member-stream event to every admitted member (§9.1), the
/// per-event cost a large community pays on each role, channel or profile change.
fn community_change(sim: &mut Sim, report: &mut Report) -> Result<()> {
    sim.reconnect(0)?;
    sim.take_meter();
    let body = zaun_community_protocol::command::role::Create {
        name: "Regulars".to_owned(),
        color: None,
        hoist: Some(true),
        mentionable: None,
        permissions: None,
    };
    let c = sim.community;
    let rid = send(sim, 0, |s, now| s.send(&body, c, None, now))?;
    sim.response(0, rid)?;
    let m = sim.take_meter();
    report.row(
        "community change",
        "role.create: engine time (command + fan-out) / msgs sent",
        format!("{} ms / {}", m.total.ns / 1_000_000, m.total.msgs),
    );
    sim.disconnect(0);
    Ok(())
}

/// One row per step and a total: rounds / requests / msgs / bytes in / engine time.
pub fn rows(report: &mut Report, phase: &str, steps: &[Step]) {
    let mut total = Step::default();
    for s in steps {
        report.row(phase, s.name, fmt(s));
        total.rounds += s.rounds;
        total.requests += s.requests;
        total.got.0 += s.got.0;
        total.got.1 += s.got.1;
        total.sent.0 += s.sent.0;
        total.sent.1 += s.sent.1;
        total.engine_ns += s.engine_ns;
        total.waited_ms += s.waited_ms;
    }
    report.row(phase, "total", fmt(&total));
}

fn fmt(s: &Step) -> String {
    format!(
        "{} rounds / {} req / {} msgs in, {} / {} msgs out / engine {} ms / waited {} ms",
        s.rounds,
        s.requests,
        s.got.0,
        kib(s.got.1),
        s.sent.0,
        s.engine_ns / 1_000_000,
        s.waited_ms
    )
}

/// The signed pair member `i` holds after its first welcome (`community.get`).
fn held_pair(
    sim: &mut Sim,
    i: usize,
) -> Result<(
    zaun_community_protocol::json::SignedJson,
    zaun_community_protocol::json::SignedJson,
)> {
    sim.reconnect(i)?;
    let c = sim.community;
    let rid = send(sim, i, |s, now| s.send(&community::Get {}, c, None, now))?;
    let info = sim
        .response(i, rid)?
        .decode::<community::Get>()
        .map_err(|e| format!("community.get: {e:?}"))?;
    sim.disconnect(i);
    Ok((info.descriptor, info.delegation))
}

/// Each channel's head: the member's persisted cursors after it read everything.
fn heads(sim: &Sim, channels: &[ChannelId]) -> Result<Vec<(ChannelId, u64)>> {
    let c = sim.community.ok_or("no community")?;
    let mut side = Writer::open(&sim.db_path)?;
    Ok(side.transaction(|tx| -> std::result::Result<_, DbError> {
        let mut out = Vec::new();
        for ch in channels {
            let next: i64 = tx.query_row(
                "SELECT next_seq FROM channel_counters WHERE community_id = ?1 AND channel_id = ?2",
                (c.as_bytes(), ch.as_bytes()),
                |r| r.get(0),
            )?;
            out.push((*ch, u64::try_from(next - 1).unwrap_or(0)));
        }
        Ok(out)
    })?)
}
