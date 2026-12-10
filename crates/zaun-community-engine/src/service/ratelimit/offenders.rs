//! Repeat offenders (specification §12 "Rate limits"): a request that arrives well before the
//! `retry_after_ms` the sender was given for that category is a strike; enough strikes start a
//! cooldown, each four times longer than the last (15 s, 1 min, 4 min, 15 min by default),
//! during which the sender's content commands are refused with `reason: "cooldown"`. A client
//! that waits as told never gets a strike: requests already in flight when the refusal left
//! (within [`GRACE_MS`] of it, or half the wait when that is shorter) and resends at the
//! advised moment (within [`SLACK_MS`], or a quarter of the wait) do not count. A level is
//! forgiven after [`DECAY_MS`] without a strike.

use std::collections::HashMap;

use zaun_community_protocol::envelope::RateCategory;

use crate::service::ratelimit::abuse::AbuseConfig;
use crate::service::ratelimit::limiter::Who;

/// Requests this soon after a refusal were sent before its answer arrived.
pub const GRACE_MS: u64 = 1_000;
/// A resend this close to the advised moment is on time.
pub const SLACK_MS: u64 = 500;
/// One cooldown level is forgiven after this long without a strike.
pub const DECAY_MS: u64 = 600_000;
/// The highest level.
const LEVEL_MAX: u8 = 8;
/// Senders tracked at most; past it, new ones are not (they still meet every budget).
const TRACKED_MAX: usize = 50_000;

/// The last hint one sender was given for one category.
#[derive(Debug, Clone, Copy, Default)]
struct Hint {
    /// When the current run of refusals began.
    at: u64,
    /// When the sender may go again.
    until: u64,
}

/// One sender's record.
#[derive(Debug, Clone, Copy, Default)]
struct Record {
    strikes: u8,
    level: u8,
    last_strike: u64,
    cooldown_until: u64,
}

/// A cooldown that just began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Escalation {
    /// Its level, 1 for the first.
    pub level: u8,
    /// When it ends.
    pub until: u64,
}

/// The hints given and the records of senders who ignored them. Eviction: [`Offenders::sweep`]
/// drops hints that ran out and records with no cooldown, no strike pending and every level
/// forgiven; at most [`TRACKED_MAX`] of each.
#[derive(Debug, Default)]
pub struct Offenders {
    hints: HashMap<(Who, RateCategory), Hint>,
    records: HashMap<Who, Record>,
}

impl Offenders {
    /// The cooldown `who` still has at `now`, ms.
    #[must_use]
    pub fn cooling(&self, who: Who, now: u64) -> Option<u64> {
        let r = self.records.get(&who)?;
        (r.cooldown_until > now).then(|| r.cooldown_until - now)
    }

    /// `who` was refused `category` at `now` and told to wait `wait_ms`. Returns the cooldown
    /// this starts, if it starts one.
    pub fn refused(
        &mut self,
        who: Who,
        category: RateCategory,
        wait_ms: u64,
        now: u64,
        cfg: &AbuseConfig,
    ) -> Option<Escalation> {
        if self.hints.len() >= TRACKED_MAX && !self.hints.contains_key(&(who, category)) {
            return None;
        }
        let hint = self.hints.entry((who, category)).or_default();
        let span = hint.until.saturating_sub(hint.at);
        let (grace, slack) = (GRACE_MS.min(span / 2), SLACK_MS.min(span / 4));
        let early = now.saturating_add(slack) < hint.until && now >= hint.at.saturating_add(grace);
        if now >= hint.until {
            hint.at = now;
        }
        hint.until = hint.until.max(now.saturating_add(wait_ms));
        if early {
            self.strike(who, now, cfg)
        } else {
            None
        }
    }

    /// Counts one strike against `who` (an ignored hint, or a penalty such as an invalid
    /// invitation). Returns the cooldown this starts, if it starts one.
    pub fn strike(&mut self, who: Who, now: u64, cfg: &AbuseConfig) -> Option<Escalation> {
        if cfg.strikes == 0
            || (self.records.len() >= TRACKED_MAX && !self.records.contains_key(&who))
        {
            return None;
        }
        let r = self.records.entry(who).or_default();
        let forgiven = now.saturating_sub(r.last_strike) / DECAY_MS;
        r.level = r
            .level
            .saturating_sub(u8::try_from(forgiven).unwrap_or(u8::MAX));
        r.last_strike = now;
        r.strikes = r.strikes.saturating_add(1);
        if r.strikes < cfg.strikes {
            return None;
        }
        r.strikes = 0;
        r.level = (r.level + 1).min(LEVEL_MAX);
        let growth = 4u64.saturating_pow(u32::from(r.level - 1));
        let ms = cfg
            .cooldown_ms
            .saturating_mul(growth)
            .min(cfg.cooldown_max_ms);
        r.cooldown_until = now.saturating_add(ms);
        Some(Escalation {
            level: r.level,
            until: r.cooldown_until,
        })
    }

    /// Forgets what no longer matters at `now`.
    pub fn sweep(&mut self, now: u64) {
        self.hints.retain(|_, h| h.until > now);
        self.records.retain(|_, r| {
            let quiet = now.saturating_sub(r.last_strike);
            r.cooldown_until > now || quiet < DECAY_MS.saturating_mul(u64::from(r.level.max(1)))
        });
    }
}
