//! What the limiter refused, for the operator (specification §12 "Rate limits"): counts by
//! rule, by reason and by sender, reported as one log line a minute when anything was refused.
//! Ids only (the first 8 characters), never content.

use std::collections::HashMap;
use std::fmt::Write as _;

use zaun_community_protocol::envelope::{RateCategory, Reason};

use crate::service::ratelimit::limiter::Who;
use crate::service::ratelimit::rules::category_name;

/// Senders counted per report at most; past it, new ones go uncounted (the totals stay exact).
const SENDERS_MAX: usize = 4_096;
/// Senders named in a report.
const TOP: usize = 5;

/// Counts since the last report. Eviction: [`Stats::report`] empties it.
#[derive(Debug, Default)]
pub struct Stats {
    rules: HashMap<(&'static str, RateCategory), u32>,
    senders: HashMap<Who, u32>,
    /// Refusals with `reason`: duplicate, cooldown, overload, concurrent, bot budget.
    reasons: [u32; 5],
    /// Cooldowns begun.
    pub cooldowns: u32,
    /// Raids begun.
    pub raids: u32,
    /// Signals dropped under load.
    pub shed_signals: u32,
    /// New connections closed at once (too many opening).
    pub opens: u32,
}

impl Stats {
    /// Counts one refusal by `rule` (`<scope>`, category), of `sender`, for `reason`.
    pub fn refused(
        &mut self,
        rule: (&'static str, RateCategory),
        sender: Option<Who>,
        reason: Option<Reason>,
    ) {
        *self.rules.entry(rule).or_default() += 1;
        if let Some(s) = sender
            && (self.senders.len() < SENDERS_MAX || self.senders.contains_key(&s))
        {
            *self.senders.entry(s).or_default() += 1;
        }
        let slot = match reason {
            Some(Reason::Duplicate) => Some(0),
            Some(Reason::Cooldown) => Some(1),
            Some(Reason::Overload) => Some(2),
            Some(Reason::Concurrent) => Some(3),
            Some(Reason::BotBudget) => Some(4),
            _ => None,
        };
        if let Some(i) = slot {
            self.reasons[i] += 1;
        }
    }

    /// The line to log for what happened since the last report, if anything did; resets.
    pub fn report(&mut self) -> Option<String> {
        let total: u32 = self.rules.values().sum();
        let quiet = total == 0 && self.cooldowns == 0 && self.raids == 0;
        if quiet && self.shed_signals == 0 && self.opens == 0 {
            return None;
        }
        let mut rules: Vec<_> = self.rules.drain().collect();
        rules.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(b.0.0)));
        let mut line = format!("rate limits: {total} refused");
        for ((scope, k), n) in rules.iter().take(8) {
            let _ = write!(line, ", {scope}.{} {n}", category_name(*k));
        }
        let [dup, cool, over, conc, bot] = std::mem::take(&mut self.reasons);
        let _ = write!(
            line,
            "; duplicate {dup}, cooldown {cool}, overload {over}, concurrent {conc}, \
             bot budget {bot}; cooldowns begun {}, raids {}, \
             signals shed {}, connections refused {}",
            self.cooldowns, self.raids, self.shed_signals, self.opens
        );
        let mut senders: Vec<_> = self.senders.drain().collect();
        senders.sort_by_key(|s| std::cmp::Reverse(s.1));
        if !senders.is_empty() {
            line.push_str("; top:");
            for (who, n) in senders.iter().take(TOP) {
                let _ = write!(line, " {} ×{n}", who.short());
            }
        }
        self.cooldowns = 0;
        self.raids = 0;
        self.shed_signals = 0;
        self.opens = 0;
        Some(line)
    }
}
