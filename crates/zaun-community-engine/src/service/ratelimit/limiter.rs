//! The layered in-memory limiter (ADR-0016 §7, specification §12): one bucket per (scope
//! key, category). Keys are connection ids, member ids, invitation secret hashes, channel,
//! community and host: never IP addresses or client fingerprints. Every refusal goes through
//! [`Limiter::refuse`], which counts it (`stats.rs`) and notes ignored hints (`offenders.rs`).

use std::collections::HashMap;

use zaun_community_protocol::envelope::{RateCategory, RateScope, Reason};

use crate::prelude::*;
use crate::service::ratelimit::abuse::AbuseConfig;
use crate::service::ratelimit::alert::Alert;
use crate::service::ratelimit::bucket::{Bucket, Rule};
use crate::service::ratelimit::dupes::Dupes;
use crate::service::ratelimit::offenders::Offenders;
use crate::service::ratelimit::raid::Raids;
use crate::service::ratelimit::rules::Rules;
use crate::service::ratelimit::stats::Stats;

pub use crate::service::ratelimit::who::Who;

/// Buckets kept before idle ones are dropped.
const SWEEP_AT: usize = 50_000;

/// `n` tokens of `category` against `who`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Charge {
    /// The scope key.
    pub who: Who,
    /// The category.
    pub category: RateCategory,
    /// Tokens.
    pub n: u32,
    /// The rule's burst scaled to this percentage (the sender's standing, `trust.rs`).
    pub pct: u16,
    /// Refused while the sender cools down (`offenders.rs`).
    pub cool: bool,
}

/// The buckets, the rules in force and the abuse state.
#[derive(Debug, Default)]
pub struct Limiter {
    /// The rules.
    pub rules: Rules,
    /// The abuse settings.
    pub abuse: AbuseConfig,
    buckets: HashMap<(Who, RateCategory), Bucket>,
    /// New connections opened (`load.rs`).
    pub(super) opens: Bucket,
    /// The transport's input backlog, per mille, and when it was told (`load.rs`).
    pub(super) backlog: (u32, u64),
    pub(super) offenders: Offenders,
    pub(super) dupes: Dupes,
    pub(super) raids: Raids,
    /// What was refused since the last report.
    pub stats: Stats,
    pub(super) alerts: Vec<Alert>,
}

impl Limiter {
    /// Takes every charge, or none: a cooldown, or the first that does not fit, gives
    /// `RATE_LIMITED`.
    ///
    /// # Errors
    /// `RATE_LIMITED{retry_after_ms, scope, category, reason?}`.
    pub fn charge(&mut self, charges: &[Charge], now: u64) -> Result<(), ErrorBody> {
        let sender = charges.iter().map(|c| c.who).find(|w| w.is_sender());
        if let Some(s) = sender
            && let Some(wait) = self.offenders.cooling(s, now)
            && let Some(c) = charges.iter().find(|c| c.cool)
        {
            let k = Some(c.category);
            let e = ErrorBody::rate_limited_because(wait, s.scope(), k, Reason::Cooldown);
            return Err(self.refuse(sender, (s.name(), c.category), e, now));
        }
        for c in charges {
            let Some(rule) = self.rule(c) else {
                continue;
            };
            let bucket = self.bucket(c.who, c.category);
            if let Err(wait) = bucket.take(rule, c.n, now) {
                let (scope, k) = (c.who.scope(), Some(c.category));
                let e = match c.who.reason() {
                    Some(r) => ErrorBody::rate_limited_because(wait, scope, k, r),
                    None => ErrorBody::rate_limited(wait, scope, k),
                };
                return Err(self.refuse(sender, (c.who.name(), c.category), e, now));
            }
        }
        for c in charges {
            if let Some(rule) = self.rule(c)
                && let Ok(next) = self.bucket(c.who, c.category).take(rule, c.n, now)
            {
                self.buckets.insert((c.who, c.category), next);
            }
        }
        if self.buckets.len() > SWEEP_AT {
            self.buckets.retain(|_, b| !b.idle(now));
        }
        Ok(())
    }

    /// `c`'s rule, scaled to its standing. Unless set itself, a `bots` rule is
    /// `bots_host_pct` of the host's.
    fn rule(&self, c: &Charge) -> Option<Rule> {
        let name = c.who.name();
        self.rules
            .get(name, c.category)
            .or_else(|| {
                let host = self.rules.get("host", c.category)?;
                (name == "bots").then(|| host.scaled(self.abuse.bots_host_pct))
            })
            .map(|r| r.scaled(c.pct))
    }

    pub(super) fn bucket(&self, who: Who, category: RateCategory) -> Bucket {
        self.buckets
            .get(&(who, category))
            .copied()
            .unwrap_or_default()
    }

    /// Counts refusal `e` of `sender` by `rule` and notes an ignored hint; returns `e`.
    pub fn refuse(
        &mut self,
        sender: Option<Who>,
        rule: (&'static str, RateCategory),
        e: ErrorBody,
        now: u64,
    ) -> ErrorBody {
        let reason = e.extras.reason.as_ref().and_then(|r| r.code());
        self.stats.refused(rule, sender, reason);
        let own = matches!(
            e.extras.scope,
            Some(RateScope::Member | RateScope::Connection | RateScope::Invite)
        );
        if let (Some(s), true) = (sender, own) {
            let wait = e.extras.retry_after_ms.unwrap_or(0);
            if let Some(up) = self.offenders.refused(s, rule.1, wait, now, &self.abuse) {
                self.escalated(s, up);
            }
        }
        e
    }

    /// Takes `n` tokens of `category` from `who` whatever is left, and counts a strike: a
    /// penalty for a command that failed in a way abuse does (an invalid invitation).
    pub fn penalize(&mut self, who: Who, category: RateCategory, n: u32, now: u64) {
        if let Some(rule) = self.rules.get(who.name(), category) {
            let next = self.bucket(who, category).force(rule, n, now);
            self.buckets.insert((who, category), next);
        }
        if let Some(up) = self.offenders.strike(who, now, &self.abuse) {
            self.escalated(who, up);
        }
    }

    /// Drops what is no longer needed at `now`.
    pub fn sweep(&mut self, now: u64) {
        self.buckets.retain(|_, b| !b.idle(now));
        self.offenders.sweep(now);
        self.dupes.sweep(now, &self.abuse);
        self.raids.sweep(now, &self.abuse);
    }

    /// Sets a rule (see [`Rules::set`]).
    pub fn set(&mut self, name: &str, burst: u32, window_ms: u64) -> bool {
        self.rules.set(name, Rule::new(burst, window_ms))
    }
}
