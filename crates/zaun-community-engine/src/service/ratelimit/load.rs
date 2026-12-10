//! Load shedding and the pre-authentication guards (specification §12 "Rate limits"): the
//! host's load is the larger of how much of its host-wide `commands` budget is in use and how
//! full the transport's input queue is. Past `shed_signals` typing and presence signals are
//! dropped; past `shed_bulk` bulk reads (history, search, sync, member lists) from members
//! without a moderation bit are refused with `reason: "overload"`, so messages and moderation
//! keep going. New connections are paced host-wide before anything is stored for them.

use zaun_community_protocol::envelope::{RateCategory as K, RateScope, Reason};

use crate::prelude::*;
use crate::service::ratelimit::limiter::{Limiter, Who};

/// What an overload refusal asks to wait: the load is measured over a second.
pub const OVERLOAD_RETRY_MS: u64 = 2_000;
/// A backlog report older than this no longer counts.
const BACKLOG_FRESH_MS: u64 = 2_000;
/// The categories shed past `shed_bulk`.
pub const BULK: [K; 3] = [K::History, K::Search, K::Sync];

impl Limiter {
    /// The transport's input queue is `permille` full at `now`.
    pub fn set_backlog(&mut self, permille: u32, now: u64) {
        self.backlog = (permille.min(1_000), now);
    }

    /// The host's load at `now`, per mille.
    #[must_use]
    pub fn load(&self, now: u64) -> u32 {
        let commands = self.rules.get("host", K::Commands).map_or(0, |rule| {
            self.bucket(Who::Host, K::Commands).used_permille(rule, now)
        });
        let (backlog, at) = self.backlog;
        let backlog = if now.saturating_sub(at) < BACKLOG_FRESH_MS {
            backlog
        } else {
            0
        };
        commands.max(backlog)
    }

    /// Whether a typing or presence signal is dropped at `now` (counted).
    pub fn shed_signal(&mut self, now: u64) -> bool {
        let shed = self.load(now) >= self.abuse.shed_signals;
        if shed {
            self.stats.shed_signals += 1;
        }
        shed
    }

    /// Refuses a bulk read of `category` by `sender` at `now` while the host is overloaded.
    ///
    /// # Errors
    /// `RATE_LIMITED{scope: "host", reason: "overload"}`.
    pub fn shed_bulk(&mut self, sender: Who, category: K, now: u64) -> Result<(), ErrorBody> {
        if !BULK.contains(&category) || self.load(now) < self.abuse.shed_bulk {
            return Ok(());
        }
        let e = ErrorBody::rate_limited_because(
            OVERLOAD_RETRY_MS,
            RateScope::Host,
            Some(category),
            Reason::Overload,
        );
        Err(self.refuse(Some(sender), ("host", category), e, now))
    }

    /// Whether a new connection may open at `now` (`host.connections`); counted when not.
    pub fn open(&mut self, now: u64) -> bool {
        match self.opens.take(self.rules.opens, 1, now) {
            Ok(next) => {
                self.opens = next;
                true
            }
            Err(_) => {
                self.stats.opens += 1;
                false
            }
        }
    }
}
