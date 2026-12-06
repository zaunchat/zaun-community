//! The distributor (specification §10.4–10.5, ADR-0007, ADR-0009): pending outbox rows in
//! `event_id` order are queued for their recipients' connections, then framed into `events`
//! batches within each member's in-flight window.
//!
//! Recipients: for a channel-stream event, every pushable connection of the community whose
//! member is admitted, can view the channel now and whose floor is below the event; for a
//! member-stream event, the `member_stream` rows. Only active, unstalled, negotiated
//! sessions get pushes; everyone else catches up with `sync.resume`, and a session left out
//! is told so when it next speaks (`Flow::missed`, `sync.resume_hint`). A row is `done` once
//! handed to the connection queues: the event itself stays in its stream, which is where a
//! member who missed it reads it (`sync.*`).
// SPEC: §10.5 "outbox rows stay": the stored event and the member's cursor are what
// guarantee delivery (§10.4); the outbox row only drives the one push attempt.
//!
//! Per drain batch, the community-wide inputs of permission resolution (owner, roles,
//! admission policy, lockdown) are read once per community, each channel once and each
//! channel's head at most once; per recipient only its member row, role ids and floor
//! (cached statements). Nothing is written between those reads and `mark_done`.

mod flush;
mod members;
pub(crate) mod strip;
mod tier;

pub(crate) use members::MemberBatches;

/// The distributor's own state between inputs: member-event batches, and the earliest time
/// a digest may be due ([`Engine::send_digests`] scans the connections only from then on).
#[derive(Debug, Default)]
pub struct Pushes {
    /// `member.*` events waiting for their community's batch.
    pub batches: MemberBatches,
    /// No connection's digest is due before this; `None` when none has marks. A lower
    /// bound: a scan before a digest is really due finds nothing and sets it again.
    pub digest_at: Option<u64>,
}

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use rusqlite::Connection;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::Engine;
use crate::conn::{QUEUE_MAX, Queued};
use crate::repo::counters;
use crate::repo::events::{self, Pending};
use crate::service::{
    Actor, ChannelView, CommunityScope, LiveEvent, ServiceError, floor_or_head, render_event,
    resolve_audience_among,
};
use crate::transport::Effects;
use tier::{Push, mentions_of, push_for};
use zaun_community_protocol::bits::Permissions;

/// Outbox rows read per batch.
const BATCH: u32 = 256;

/// Per-drain-batch caches: community-wide permission inputs, loaded members, channels and
/// channel heads.
#[derive(Default)]
struct Cache {
    scopes: HashMap<CommunityId, CommunityScope>,
    actors: HashMap<(CommunityId, MemberId), Option<Actor>>,
    channels: HashMap<(CommunityId, ChannelId), Option<ChannelView>>,
    heads: HashMap<(CommunityId, ChannelId), u64>,
    /// Bots without `message_content` (§8.13).
    stripped: HashMap<(CommunityId, MemberId), bool>,
}

impl Engine {
    /// Drains the outbox into connection queues, adds the due member-event batches and
    /// digests, then flushes every queue.
    pub(crate) fn distribute(&mut self, now: u64, out: &mut Effects) {
        if let Err(e) = self.drain(now) {
            self.note(format!("distributor: {e:?}"));
        }
        self.flush_member_batches(now);
        self.send_digests(now);
        self.flush_all(now, out);
    }

    /// Queues a live event for the active members of its audience (§9.1); not stored.
    ///
    /// Only members with a pushable connection can get it, so the audience is resolved
    /// among those alone (the same members as resolving it whole and then skipping the
    /// others), not over every member of the community.
    ///
    /// `member.joined`, `member.left` and `member.updated` wait for the community's next
    /// batch instead ([`MemberBatches`]).
    pub(crate) fn push_live(&mut self, live: &LiveEvent, now: u64) {
        if members::batched(&live.json) {
            return self.pushes.batches.add(live.clone());
        }
        let c = live.community;
        // A member whose live connection is pushable has a pushable connection, so the
        // others are left out before the per-member check.
        let mut online: Vec<MemberId> = self
            .conns
            .iter()
            .filter(|s| s.pushable(now))
            .filter_map(|s| s.binding.filter(|(bc, _)| *bc == c).map(|(_, m)| m))
            .collect();
        online.sort_unstable();
        online.dedup();
        online.retain(|m| self.conns.of_member(c, *m).is_some_and(|s| s.pushable(now)));
        if online.is_empty() {
            return;
        }
        match resolve_audience_among(self.db.conn(), c, &live.audience, now, &online) {
            Ok(members) => {
                // One copy of the text for every recipient.
                let json: Arc<str> = Arc::from(live.json.as_str());
                for m in members {
                    self.enqueue(
                        live.community,
                        m,
                        now,
                        Queued {
                            json: Arc::clone(&json),
                            member_seq: None,
                            channel: None,
                        },
                    );
                }
            }
            Err(e) => self.note(format!("live audience: {e}")),
        }
    }

    fn enqueue(&mut self, c: CommunityId, m: MemberId, now: u64, item: Queued) {
        if let Some(conn) = self.conns.of_member(c, m)
            && conn.pushable(now)
        {
            conn.flow.queue.push_back(item);
            if conn.flow.queue.len() > QUEUE_MAX {
                conn.flow.stall();
            }
        }
    }

    fn drain(&mut self, now: u64) -> Result<(), ServiceError> {
        loop {
            let pending = events::pending(self.db.conn(), BATCH)?;
            if pending.is_empty() {
                return Ok(());
            }
            self.note_missed(&pending, now);
            let mut cache = Cache::default();
            for p in &pending {
                for (c, m, item, push) in self.recipients(p, now, &mut cache)? {
                    self.deliver(c, m, now, item, push);
                }
            }
            let ids: Vec<i64> = pending.iter().map(|p| p.event_id).collect();
            self.db.transaction(|tx| events::mark_done(tx, &ids, now))?;
            if pending.len() < BATCH as usize {
                return Ok(());
            }
        }
    }

    /// Marks every session of the batch's communities that cannot be pushed to now
    /// (inactive or stalled) as having missed pushes.
    fn note_missed(&mut self, pending: &[Pending], now: u64) {
        let mut communities: Vec<CommunityId> = pending.iter().map(|p| p.community).collect();
        communities.sort_unstable();
        communities.dedup();
        for conn in self.conns.iter_mut() {
            let session = conn.version.is_some() && !conn.closing;
            if session
                && conn
                    .binding
                    .is_some_and(|(c, _)| communities.binary_search(&c).is_ok())
                && !conn.pushable(now)
            {
                conn.flow.missed = true;
            }
        }
    }

    /// Who gets `p` now, with the rendered envelope and how (§10.5 tiers).
    fn recipients(
        &self,
        p: &Pending,
        now: u64,
        cache: &mut Cache,
    ) -> Result<Vec<(CommunityId, MemberId, Queued, Push)>, ServiceError> {
        let conn = self.db.conn();
        let c = p.community;
        let mut out = Vec::new();
        let Some((ch, seq)) = p.channel else {
            for (m, mseq) in events::recipients(conn, p.event_id)? {
                let item = Queued {
                    json: render_event(&p.payload, Some(mseq))?.into(),
                    member_seq: Some(mseq),
                    channel: None,
                };
                out.push((c, m, item, Push::Full));
            }
            return Ok(out);
        };
        let targets: Vec<MemberId> = self
            .conns
            .iter()
            .filter(|s| s.pushable(now))
            .filter_map(|s| s.binding.filter(|(bc, _)| *bc == c).map(|(_, m)| m))
            .collect();
        if targets.is_empty() {
            return Ok(out);
        }
        // Rendered once; every recipient but a bot without `message_content` shares it.
        let json: Arc<str> = render_event(&p.payload, Some(seq))?.into();
        if let Entry::Vacant(slot) = cache.channels.entry((c, ch)) {
            slot.insert(ChannelView::load(conn, c, ch)?);
        }
        let Some(Some(view)) = cache.channels.get(&(c, ch)) else {
            return Ok(out);
        };
        let mentions = mentions_of(&p.payload);
        let heads = &mut cache.heads;
        for m in targets {
            let actor = load_actor(conn, &mut cache.scopes, &mut cache.actors, c, m, now)?;
            let Some(actor) = actor.filter(|a| a.state().is_admitted()) else {
                continue;
            };
            // One resolution answers both visibility and the push tier.
            let perms = actor.resolver(now).channel(&view.input());
            if perms.has(Permissions::VIEW_CHANNEL)
                && seq > floor_or_head(conn, actor, ch, || head(conn, heads, c, ch))?
            {
                let strip = match actor.member.bot_id {
                    None => false,
                    Some(_) => match cache.stripped.entry((c, m)) {
                        Entry::Occupied(e) => *e.get(),
                        Entry::Vacant(e) => *e.insert(strip::needs_stripping(conn, c, m)?),
                    },
                };
                let json = if strip {
                    strip::for_bot(conn, c, m, &json)?.into()
                } else {
                    Arc::clone(&json)
                };
                let push = push_for(actor, view, &perms, mentions.as_ref());
                out.push((
                    c,
                    m,
                    Queued {
                        json,
                        member_seq: None,
                        channel: Some((ch, seq)),
                    },
                    push,
                ));
            }
        }
        Ok(out)
    }
}

/// Member `m` of `c`, the same as `Actor::load` at `now`, from the batch's scope of `c`.
fn load_actor<'c>(
    conn: &Connection,
    scopes: &mut HashMap<CommunityId, CommunityScope>,
    cache: &'c mut HashMap<(CommunityId, MemberId), Option<Actor>>,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> Result<Option<&'c Actor>, ServiceError> {
    if let Entry::Vacant(slot) = cache.entry((c, m)) {
        let scope = match scopes.entry(c) {
            Entry::Occupied(s) => s.into_mut(),
            Entry::Vacant(s) => s.insert(CommunityScope::load(conn, c, now)?),
        };
        slot.insert(scope.actor(conn, m)?);
    }
    Ok(cache.get(&(c, m)).and_then(Option::as_ref))
}

/// The head of channel `ch` of `c`, read once per batch.
fn head(
    conn: &Connection,
    heads: &mut HashMap<(CommunityId, ChannelId), u64>,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<u64> {
    if let Some(h) = heads.get(&(c, ch)) {
        return Ok(*h);
    }
    let h = counters::channel(conn, c, ch)?.head;
    heads.insert((c, ch), h);
    Ok(h)
}
