//! Timers run by [`Engine::tick`]: the connections' own timers (unbound and closing
//! deadlines, the stall timeout, fragment expiry, acked cursors; `engine/timers.rs`), periodic
//! retention and lockdown expiry, the membership timers (probation end,
//! pending expiry, suspension end; `service/membership/timers.rs`), coalesced typing signals, the
//! digest and member-event batch deadlines (sent by the distributor) and
//! the sweeps of the in-memory rate limiter and signal state. Each pass touches only what is
//! due.

pub(crate) use crate::service::membership::defaults::default_activity;

use crate::Engine;
use crate::repo::{bot_logs, retention};
use crate::service::ratelimit::quota;
use crate::transport::Effects;

/// How often retention runs (`schema.md`, "Retention and eviction").
const SWEEP_MS: u64 = 60_000;
/// The most batches of one retention step per pass.
const SWEEP_ROUNDS: usize = 10;
/// How often the membership timers, lockdown expiry and the in-memory sweeps run.
const PASS_MS: u64 = 1_000;

impl Engine {
    /// Runs every due timer.
    pub(crate) fn run_timers(&mut self, now: u64, out: &mut Effects) {
        self.connection_timers(now, out);
        // A review bot that stopped is noticed on the 1 s pass; its deadline on time.
        let pass = now >= self.guard.next_pass_ms;
        self.review_timers(now, pass, out);
        if now >= self.next_sweep_ms {
            self.next_sweep_ms = now.saturating_add(SWEEP_MS);
            self.retention(now);
            self.expression_sweep(now, out);
            // Deletions since the last pass (retention, tombstones, edits) leave the log.
            if let Err(e) = self.db.checkpoint() {
                self.note(format!("checkpoint: {e}"));
            }
            if let Err(e) = self.db.transaction(|tx| quota::prune(tx, now)) {
                self.note(format!("rate counters: {e}"));
            }
            // Direct-message requests expire after 14 days (§8.15.1).
            if let Err(e) = self
                .db
                .transaction(|tx| crate::service::dm_requests::sweep(tx, now))
            {
                self.note(format!("dm requests: {e:?}"));
            }
            // Bot log entries keep 24 hours (§8.13 `bot.logs`).
            if let Err(e) = self.db.transaction(|tx| bot_logs::sweep(tx, now)) {
                self.note(format!("bot logs: {e}"));
            }
        }
        if now >= self.guard.next_pass_ms {
            self.guard.next_pass_ms = now.saturating_add(PASS_MS);
            self.lockdown_expiry(now);
            self.membership_timers(now, out);
            self.guard.limiter.sweep(now);
            self.safety_alerts(now);
            self.guard
                .bot_refusals
                .retain(|_, at| now.saturating_sub(*at) < crate::engine::bots::REFUSAL_NOTE_MS);
            self.guard.signals.sweep(now);
            self.host.presences.borrow_mut().sweep(now);
            self.voice_sweep(now);
            self.interaction_timers(now);
            self.status_timers(now);
        }
        self.flush_typing(now, out);
        // The connections that changed (a stall, inactivity, a close) update presence
        // liveness first, so the lists due now carry it.
        self.settle(now, out);
        self.flush_presence(now, out);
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

    /// Posts the limiter's alerts (`ratelimit/alert.rs`), each in a transaction of its own.
    fn safety_alerts(&mut self, now: u64) {
        for a in self.guard.limiter.take_alerts() {
            let posted = self
                .db
                .transaction(|tx| crate::service::ratelimit::alert::post(tx, a, now));
            if let Err(e) = posted {
                self.note(format!("safety alert: {e:?}"));
            }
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
        [
            self.conns.next_due(),
            Some(self.next_sweep_ms),
            self.guard.signals.next_due(),
            self.host.presences.borrow().next_due(),
            self.pushes.digest_at,
            self.pushes.batches.next_due(),
            self.next_attachment_deadline(),
            self.host.reviews.borrow().next_due(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}
