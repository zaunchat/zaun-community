//! Join floods (specification §12 "Rate limits", governance §9): admissions to one community
//! are counted per `raid_window_ms`. When they reach `raid_joins` and five times the usual
//! rate, the community is under a raid for `raid_ms` (extended while it lasts): new members'
//! content budgets shrink to `raid_new_pct`, and the owner and `MANAGE_SAFETY` holders are told
//! once (`safety.alert`, suggesting a lockdown). The host never locks a community down itself.

use std::collections::HashMap;

use crate::prelude::*;
use crate::service::ratelimit::abuse::AbuseConfig;

/// One community's joins.
#[derive(Debug, Clone, Copy, Default)]
struct Joins {
    start: u64,
    count: u32,
    prev: u32,
    /// The usual joins per window, a slow moving average.
    usual: u32,
    raid_until: u64,
}

/// A raid that just began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RaidStart {
    /// The community.
    pub community: CommunityId,
    /// Joins counted in the window.
    pub joins: u32,
    /// The window, seconds.
    pub window_s: u32,
    /// Until when new members stay slowed (extended while the raid lasts).
    pub until: u64,
}

/// Joins by community. Eviction: [`Raids::sweep`] drops communities with no join for two
/// windows and no raid running (their usual rate starts again from zero).
#[derive(Debug, Default)]
pub struct Raids {
    communities: HashMap<CommunityId, Joins>,
}

impl Raids {
    /// Counts one admission to `c` at `now`; returns the raid it starts, if any.
    pub fn joined(&mut self, c: CommunityId, now: u64, cfg: &AbuseConfig) -> Option<RaidStart> {
        if cfg.raid_joins == 0 {
            return None;
        }
        let w = cfg.raid_window_ms.max(1);
        let j = self.communities.entry(c).or_default();
        let windows = now.saturating_sub(j.start) / w;
        if windows > 0 {
            j.usual = (j.usual.saturating_mul(7).saturating_add(j.count)) / 8;
            for _ in 1..windows.min(8) {
                j.usual = j.usual.saturating_mul(7) / 8;
            }
            j.prev = if windows == 1 { j.count } else { 0 };
            j.count = 0;
            j.start = now - now.saturating_sub(j.start) % w;
        }
        j.count = j.count.saturating_add(1);
        // The previous window's share of a window sliding back from `now`.
        let left = w.saturating_sub(now.saturating_sub(j.start));
        let carried = u64::from(j.prev).saturating_mul(left) / w;
        let joins = j
            .count
            .saturating_add(u32::try_from(carried).unwrap_or(u32::MAX));
        if joins < cfg.raid_joins.max(j.usual.saturating_mul(5)) {
            return None;
        }
        let starting = j.raid_until <= now;
        j.raid_until = now.saturating_add(cfg.raid_ms);
        starting.then_some(RaidStart {
            community: c,
            joins,
            window_s: u32::try_from(w / 1000).unwrap_or(u32::MAX),
            until: j.raid_until,
        })
    }

    /// Whether `c` is under a raid at `now`.
    #[must_use]
    pub fn active(&self, c: CommunityId, now: u64) -> bool {
        self.communities.get(&c).is_some_and(|j| j.raid_until > now)
    }

    /// Forgets quiet communities at `now`.
    pub fn sweep(&mut self, now: u64, cfg: &AbuseConfig) {
        let quiet = cfg.raid_window_ms.saturating_mul(2);
        self.communities
            .retain(|_, j| j.raid_until > now || now.saturating_sub(j.start) < quiet);
    }
}
