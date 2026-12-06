//! The engine's in-memory abuse state: the layered rate limiter (ADR-0016 §7, specification
//! §12) and the ephemeral signal state (§10.5). Neither is persisted; the admission and
//! creation quotas that must survive a restart live in `rate_counters`.

#[path = "../service/rl_bill.rs"]
pub(crate) mod rl_bill;
#[path = "../service/rl_bucket.rs"]
pub(crate) mod rl_bucket;
#[path = "../service/rl_limiter.rs"]
pub(crate) mod rl_limiter;
#[path = "../service/rl_plan.rs"]
pub(crate) mod rl_plan;
#[path = "../service/rl_quota.rs"]
pub(crate) mod rl_quota;
#[path = "../service/rl_rules.rs"]
pub(crate) mod rl_rules;
#[path = "../service/rl_standing.rs"]
pub(crate) mod rl_standing;
#[path = "../service/sig_state.rs"]
pub(crate) mod sig_state;

use crate::Engine;

/// The limiter, the signal state and the next membership-timer pass.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Token buckets by scope and category.
    pub limiter: rl_limiter::Limiter,
    /// Throttle, viewing and typing state.
    pub signals: sig_state::Signals,
    /// When the membership timers and sweeps run next.
    pub next_pass_ms: u64,
}

impl Engine {
    /// Sets one host rate limit: `burst` tokens per `window_ms`. `name` is
    /// `<scope>.<category>` (scope `connection`, `member`, `invite`, `channel`, `community`,
    /// `probation` (by default a quarter of `community`) or `host`; category as in §11
    /// `RATE_LIMITED`, e.g. `member.messages`) or
    /// `quota.<scope>` for a persisted quota (`community_create_host`, `admission_invite`,
    /// `membership_request_host`). Returns `false` for an unknown name.
    /// Limits are configuration and are not persisted.
    pub fn set_rate_limit(&mut self, name: &str, burst: u32, window_ms: u64) -> bool {
        self.guard.limiter.set(name, burst, window_ms)
    }
}
