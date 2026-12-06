//! Timers run by [`Engine::tick`]: unbound and closing deadlines, the stall timeout, fragment
//! expiry, periodic retention and lockdown expiry, the membership timers (probation end,
//! pending expiry, suspension end; `service/mbr_timers.rs`), coalesced typing signals, the
//! digest and member-event batch deadlines (sent by the distributor) and
//! the sweeps of the in-memory rate limiter and signal state. Each pass touches only what is
//! due.

#[path = "service/mbr_timers.rs"]
mod mbr_timers;

pub(crate) use mbr_timers::mbr_defaults::default_activity;

use crate::Engine;
use crate::pipeline::rl_quota;
use crate::repo::{connections, retention};
use crate::transport::{Control, Effects};

/// How often retention runs (`schema.md`, "Retention and eviction").
const SWEEP_MS: u64 = 60_000;
/// The most batches of one retention step per pass.
const SWEEP_ROUNDS: usize = 10;
/// How soon to tick again while fragment reassemblies are open (they expire after 60 s).
const REASSEMBLY_POLL_MS: u64 = 1_000;
/// How often the membership timers, lockdown expiry and the in-memory sweeps run.
const PASS_MS: u64 = 1_000;

impl Engine {
    /// Runs every due timer.
    pub(crate) fn run_timers(&mut self, now: u64, out: &mut Effects) {
        let due: Vec<_> = self
            .conns
            .iter()
            .filter(|c| c.deadline.is_some_and(|d| d <= now))
            .map(|c| (c.tref.clone(), c.conn_id))
            .collect();
        for (tref, id) in due {
            if let Some(mut state) = self.conns.remove(&tref) {
                self.persist_ack_of(&mut state, now);
            }
            if let Err(e) = connections::delete(self.db.conn(), id) {
                self.note(format!("expire connection: {e}"));
            }
            out.control.push(Control::Close(tref));
        }
        for conn in self.conns.iter_mut() {
            if conn.flow.stall_due(now) {
                conn.flow.stall();
            }
        }
        self.conns.expire_fragments(now);
        self.persist_acks(now, false);
        if now >= self.next_sweep_ms {
            self.next_sweep_ms = now.saturating_add(SWEEP_MS);
            self.retention(now);
            // Deletions since the last pass (retention, tombstones, edits) leave the log.
            if let Err(e) = self.db.checkpoint() {
                self.note(format!("checkpoint: {e}"));
            }
            if let Err(e) = self.db.transaction(|tx| rl_quota::prune(tx, now)) {
                self.note(format!("rate counters: {e}"));
            }
        }
        if now >= self.guard.next_pass_ms {
            self.guard.next_pass_ms = now.saturating_add(PASS_MS);
            self.lockdown_expiry(now);
            self.membership_timers(now, out);
            self.guard.limiter.sweep(now);
            self.guard.signals.sweep(now);
            self.host.presences.borrow_mut().sweep(now);
            self.voice_sweep(now);
            self.interaction_timers(now);
            self.status_timers(now);
        }
        self.flush_typing(now, out);
        self.presence_timers(now, out);
    }

    /// Runs every retention step, each batch in a transaction of its own; a step whose batch
    /// came back full runs again, at most [`SWEEP_ROUNDS`] times per pass. Returns the rows
    /// removed.
    fn retention(&mut self, now: u64) -> usize {
        let mut total = 0;
        for (name, step) in retention::STEPS {
            for _ in 0..SWEEP_ROUNDS {
                match self.db.transaction(|tx| step(tx, now)) {
                    Ok(n) => {
                        total += n;
                        if n < retention::BATCH {
                            break;
                        }
                    }
                    Err(e) => {
                        self.note(format!("retention ({name}): {e}"));
                        break;
                    }
                }
            }
        }
        total
    }

    /// Ends lockdowns whose `expires_at` passed (specification §8.10): audit, inactive
    /// `moderation.lockdown.updated` to every member.
    fn lockdown_expiry(&mut self, now: u64) {
        if let Err(e) = self
            .db
            .transaction(|tx| crate::service::moderation_tick(tx, now))
        {
            self.note(format!("moderation: {e:?}"));
        }
    }

    /// Fails interactions not answered in time and forgets expired ones (§8.14).
    fn interaction_timers(&mut self, now: u64) {
        match self
            .db
            .transaction(|tx| crate::service::interaction_timers(tx, now))
        {
            Ok(events) => {
                for e in &events {
                    self.push_live(e, now);
                }
            }
            Err(e) => self.note(format!("interactions: {e:?}")),
        }
    }

    /// Clears custom statuses whose time is up (§8.3).
    fn status_timers(&mut self, now: u64) {
        match self
            .db
            .transaction(|tx| crate::service::status_timers(tx, now))
        {
            Ok(events) => {
                for e in &events {
                    self.push_live(e, now);
                }
            }
            Err(e) => self.note(format!("member status: {e:?}")),
        }
    }

    /// The earliest pending timer.
    pub(crate) fn earliest_timer(&self) -> Option<u64> {
        let now = self.clock.now_ms();
        self.conns
            .iter()
            .flat_map(|c| {
                let poll = (c.reassembler.open_count() > 0)
                    .then(|| now.saturating_add(REASSEMBLY_POLL_MS));
                [c.deadline, c.flow.stall_deadline(), poll]
            })
            .flatten()
            .chain(std::iter::once(self.next_sweep_ms))
            .chain(self.guard.signals.next_due())
            .chain(self.next_presence_deadline(now))
            .chain(self.next_digest_deadline(now))
            .chain(self.batches.next_due())
            .chain(self.next_attachment_deadline())
            .min()
    }
}
