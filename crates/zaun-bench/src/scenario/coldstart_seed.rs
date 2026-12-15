//! The large community of the cold-start scenario: channels over the protocol, then members
//! and history straight into `host.db` (admitting 20 000 members over the protocol takes hours
//! of engine time, and the cold start reads them, it does not admit them).

use crate::prelude::*;

use zaun_community_engine::db::{DbError, Writer};
use zaun_community_protocol::command::channel;
use zaun_community_protocol::ids::{ChannelId, MemberId, MessageId};
use zaun_community_protocol::model::ChannelKind;

use crate::simulation::setup::send;

/// Rows per transaction.
const BATCH: usize = 5_000;
/// Simulated time between two loaded messages of one channel, ms.
const GAP_MS: u64 = 20_000;
/// Refusals of one `channel.create` waited out before the run fails.
const RETRIES_MAX: usize = 100;

/// A xorshift64 generator: deterministic, no dependency.
pub struct Rng(pub u64);

impl Rng {
    /// The next value.
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value in `0..n`.
    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }
}

/// The owner (node 0) creates `n` more text channels; returns their ids.
///
/// # Errors
/// A refused or failed `channel.create` that does not succeed after waiting.
pub fn channels(sim: &mut Sim, n: usize) -> Result<Vec<ChannelId>> {
    sim.reconnect(0)?;
    let c = sim.community;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let body = channel::Create {
            kind: ChannelKind::Text,
            name: format!("channel-{k:03}"),
            topic: Some(format!(
                "Topic of channel {k}: what people talk about here."
            )),
            parent_id: None,
            position: None,
            slowmode_s: None,
            overrides: None,
            retention: None,
            typing: None,
            user_limit: None,
            encrypted: false,
            bitrate: None,
        };
        let rid = send(sim, 0, |s, now| s.send(&body, c, None, now))?;
        let mut done = None;
        for _ in 0..RETRIES_MAX {
            if sim.nodes[0].responses.iter().any(|r| r.request_id == rid) {
                let made = sim
                    .response(0, rid)?
                    .decode::<channel::Create>()
                    .map_err(|e| format!("channel.create: {e:?}"))?;
                done = Some(made.channel_id);
                break;
            }
            // Refused for now (the session resends it when due): wait in simulated time.
            let at = sim.nodes[0].retry_at.take().unwrap_or(sim.now() + 1_000);
            sim.clock.advance(at.saturating_sub(sim.now()).max(1));
            sim.tick();
            crate::simulation::online::poll(sim, &[0]);
        }
        out.push(done.ok_or("channel.create: still refused")?);
    }
    sim.nodes[0].responses.clear();
    sim.disconnect(0);
    Ok(out)
}

/// A synthetic member id: `0xEE`, then the index.
fn synthetic_id(k: usize) -> MemberId {
    let mut b = [0xEE; 16];
    b[8..].copy_from_slice(&(k as u64).to_be_bytes());
    MemberId::from_bytes(b)
}

/// Inserts `n` active members who never connect (with the stream counter and delivery rows
/// admission makes), named like admitted ones; returns their ids.
///
/// # Errors
/// SQLite errors.
pub fn members(sim: &Sim, n: usize) -> Result<Vec<MemberId>> {
    let Some(c) = sim.community else {
        return Err("no community".into());
    };
    let mut side = Writer::open(&sim.db_path)?;
    let now = i64::try_from(sim.now()).unwrap_or(i64::MAX);
    let ids: Vec<MemberId> = (0..n).map(synthetic_id).collect();
    for first in (0..n).step_by(BATCH) {
        side.transaction(|tx| -> std::result::Result<(), DbError> {
            let mut insert = tx.prepare_cached(
                "INSERT INTO members (community_id, member_id, member_key, member_key_hash, \
                 nickname, state, requested_at, joined_at, approved_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?6, ?6)",
            )?;
            let mut counter = tx.prepare_cached(
                "INSERT INTO member_counters (community_id, member_id) VALUES (?1, ?2)",
            )?;
            let mut delivery = tx.prepare_cached(
                "INSERT INTO delivery_state (community_id, member_id) VALUES (?1, ?2)",
            )?;
            for (k, id) in ids.iter().enumerate().skip(first).take(BATCH) {
                let mut hash = [0xEE_u8; 32];
                hash[24..].copy_from_slice(&(k as u64).to_be_bytes());
                insert.execute((
                    c.as_bytes(),
                    id.as_bytes(),
                    hash.as_slice(),
                    hash.as_slice(),
                    format!("synthetic member {k}"),
                    now - i64::try_from(k).unwrap_or(0),
                ))?;
                counter.execute((c.as_bytes(), id.as_bytes()))?;
                delivery.execute((c.as_bytes(), id.as_bytes()))?;
            }
            Ok(())
        })?;
    }
    Ok(ids)
}

/// Loads `n` messages into `channel`, ending before the simulated now: four in five from
/// `active` (the people who talk), the rest from `all`. Message stream rows are not written:
/// the cold start reads history, not streams.
///
/// # Errors
/// SQLite errors.
pub fn history(
    sim: &Sim,
    channel: ChannelId,
    (active, all): (&[MemberId], &[MemberId]),
    n: usize,
    rng: &mut Rng,
) -> Result<()> {
    let Some(c) = sim.community else {
        return Err("no community".into());
    };
    let mut side = Writer::open(&sim.db_path)?;
    let start_ms = sim.now().saturating_sub(n as u64 * GAP_MS + 1);
    for first in (0..n).step_by(BATCH) {
        let rows: Vec<(MessageId, MemberId)> = (first..n.min(first + BATCH))
            .map(|_| {
                let pool = if rng.below(5) < 4 { active } else { all };
                Ok((MessageId::random()?, pool[rng.below(pool.len())]))
            })
            .collect::<Result<_>>()?;
        side.transaction(|tx| -> std::result::Result<(), DbError> {
            let head: i64 = tx.query_row(
                "SELECT next_seq FROM channel_counters WHERE community_id = ?1 AND channel_id = ?2",
                (c.as_bytes(), channel.as_bytes()),
                |r| r.get(0),
            )?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO messages (community_id, channel_id, message_id, created_seq, \
                 author_member_id, content, policy_rev, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
                 (SELECT history_policy_rev FROM channels WHERE community_id = ?1 AND channel_id = ?2), ?7)",
            )?;
            for (k, (id, author)) in rows.iter().enumerate() {
                let i = first + k;
                let at = start_ms + i as u64 * GAP_MS;
                insert.execute((
                    c.as_bytes(),
                    channel.as_bytes(),
                    id.as_bytes(),
                    head + i64::try_from(k).unwrap_or(0),
                    author.as_bytes(),
                    format!(
                        "message {i} in this channel: a sentence or two of ordinary chat, \
                         about as long as most people write."
                    ),
                    i64::try_from(at).unwrap_or(i64::MAX),
                ))?;
            }
            tx.execute(
                "UPDATE channel_counters SET next_seq = next_seq + ?3 \
                 WHERE community_id = ?1 AND channel_id = ?2",
                (
                    c.as_bytes(),
                    channel.as_bytes(),
                    i64::try_from(rows.len()).unwrap_or(0),
                ),
            )?;
            Ok(())
        })?;
    }
    Ok(())
}
