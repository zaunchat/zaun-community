//! The distribution pass: pending outbox rows to recipients, live pushes, and the per-member
//! queues.

// SPEC: §10.5 "outbox rows stay": the stored event and the member's cursor are what
// guarantee delivery (§10.4); the outbox row only drives the one push attempt.
//!
//! Per drain batch, in one read transaction, the community-wide inputs of permission
//! resolution (owner, roles, admission policy, lockdown) are read once per community, each
//! channel once and each channel's head at most once, and the recipients' member rows, role
//! ids and floors for all of them at once (`distrib/cache.rs`). Nothing is written between
//! those reads and `mark_done`.

use crate::distrib::members::MemberBatches;

/// The distributor's own state between inputs: member-event batches, and the earliest time
/// a digest may be due ([`Engine::send_digests`] scans the connections only from then on).
#[derive(Debug, Default)]
pub struct Pushes {
    /// `member.*` events waiting for their community's batch.
    pub batches: MemberBatches,
    /// No connection's digest is due before this; `None` when none has marks. A lower
    /// bound: a scan before a digest is really due finds nothing and sets it again.
    pub digest_at: Option<u64>,
    /// The text before each edit whose `message.updated` is not distributed yet, for hosted
    /// bots ([`crate::distrib::strip::with_before`]); in memory only, never stored.
    pub befores: Befores,
}

/// Edits' previous texts by (community, channel, `channel_seq`), bounded.
#[derive(Debug, Default)]
pub struct Befores(std::collections::HashMap<(CommunityId, ChannelId, u64), String>);

impl Befores {
    /// The most kept; past it the map is cleared (bots then get no `before`, nothing else
    /// changes).
    const MAX: usize = 10_000;

    /// Keeps `before` for the edit at `(c, ch, seq)`.
    pub(crate) fn note(&mut self, c: CommunityId, ch: ChannelId, seq: u64, before: String) {
        if self.0.len() >= Self::MAX {
            self.0.clear();
        }
        self.0.insert((c, ch, seq), before);
    }

    /// Takes the text before the edit at `(c, ch, seq)`.
    pub(crate) fn take(&mut self, c: CommunityId, ch: ChannelId, seq: u64) -> Option<String> {
        self.0.remove(&(c, ch, seq))
    }
}

use std::sync::Arc;

use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::Engine;
use crate::conn::{QUEUE_MAX, Queued};
use crate::distrib::cache::Cache;
use crate::repo::events::{self, Pending};
use crate::service::{LiveEvent, ServiceError, resolve_audience_among};
use crate::transport::Effects;

/// Outbox rows read per batch.
const BATCH: u32 = 256;

impl Engine {
    /// Drains the outbox into connection queues, adds the due member-event batches and
    /// digests, then flushes the queues that changed (`engine/settle.rs`).
    pub(crate) fn distribute(&mut self, now: u64, out: &mut Effects) {
        if let Err(e) = self.drain(now) {
            self.note(format!("distributor: {e:?}"));
        }
        self.flush_member_batches(now);
        self.send_digests(now);
        self.settle(now, out);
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
        if crate::distrib::members::batched(&live.json) {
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
                let urgent = urgent(&live.json);
                for m in members {
                    self.enqueue(
                        live.community,
                        m,
                        now,
                        Queued {
                            json: Arc::clone(&json),
                            member_seq: None,
                            channel: None,
                            urgent,
                        },
                    );
                }
            }
            Err(e) => self.note(format!("live audience: {e}")),
        }
    }

    pub(super) fn enqueue(&mut self, c: CommunityId, m: MemberId, now: u64, item: Queued) {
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
            // One read transaction per batch: one snapshot and one read lock for all its
            // reads, instead of one per statement; ended before the batch is marked done.
            self.db.begin_read()?;
            let batch = self.drain_batch(now);
            self.db.end_read()?;
            let ids = batch?;
            if ids.is_empty() {
                return Ok(());
            }
            self.db.transaction(|tx| events::mark_done(tx, &ids, now))?;
            if ids.len() < BATCH as usize {
                return Ok(());
            }
        }
    }

    /// Queues one batch of pending rows for their recipients; returns their event ids.
    fn drain_batch(&mut self, now: u64) -> Result<Vec<i64>, ServiceError> {
        let pending = events::pending(self.db.conn(), BATCH)?;
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        self.note_missed(&pending, now);
        let mut cache = Cache::default();
        for p in &pending {
            let before = p
                .channel
                .and_then(|(ch, seq)| self.pushes.befores.take(p.community, ch, seq));
            for (c, m, item, push, author) in
                self.recipients(p, now, &mut cache, before.as_deref())?
            {
                self.deliver((c, m), now, item, push, author);
            }
        }
        Ok(pending.iter().map(|p| p.event_id).collect())
    }

    /// Marks every session of the batch's communities that cannot be pushed to now
    /// (inactive or stalled) as having missed pushes.
    fn note_missed(&mut self, pending: &[Pending], now: u64) {
        let mut communities: Vec<CommunityId> = pending.iter().map(|p| p.community).collect();
        communities.sort_unstable();
        communities.dedup();
        for conn in self.conns.iter_mut_unmarked() {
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
}

/// Whether the live event `json` must never be held (`push.hold`, §10.5 "Holding pushes"):
/// voice (joins, leaves, signalling, keys), the answers to interactions (a command's reply,
/// modal, autocomplete, failure) and the end of a membership wait for nothing.
fn urgent(json: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Kind<'a> {
        #[serde(borrow, rename = "type")]
        kind: std::borrow::Cow<'a, str>,
    }
    serde_json::from_str::<Kind<'_>>(json).is_ok_and(|k| {
        k.kind.starts_with("voice.")
            || k.kind.starts_with("interaction.")
            || k.kind == "member.removed"
            || k.kind == "sync.resume_hint"
    })
}

#[cfg(test)]
mod tests {
    use super::urgent;

    #[test]
    fn voice_interactions_and_the_end_of_a_membership_are_never_held() {
        for kind in [
            "voice.signal",
            "voice.joined",
            "interaction.message",
            "interaction.autocomplete",
            "member.removed",
            "sync.resume_hint",
        ] {
            assert!(
                urgent(&format!(r#"{{"v":1,"type":"{kind}","body":{{}}}}"#)),
                "{kind}"
            );
        }
        for kind in [
            "member.updated",
            "signal.typing",
            "channel.activity",
            "role.updated",
        ] {
            assert!(
                !urgent(&format!(r#"{{"v":1,"type":"{kind}","body":{{}}}}"#)),
                "{kind}"
            );
        }
        // A nested `type` is not the event's.
        assert!(!urgent(
            r#"{"v":1,"body":{"activity":{"type":"voice.x"}},"type":"member.updated"}"#
        ));
    }
}
