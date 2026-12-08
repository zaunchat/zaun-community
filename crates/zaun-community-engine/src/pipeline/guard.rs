//! The engine's in-memory abuse state: the layered rate limiter (ADR-0016 §7, specification
//! §12) and the ephemeral signal state (§10.5). Neither is persisted; the admission and
//! creation quotas that must survive a restart live in `rate_counters`.

use crate::Engine;

/// The limiter, the signal state and the next membership-timer pass.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Token buckets by scope and category.
    pub limiter: crate::service::ratelimit::limiter::Limiter,
    /// Throttle, viewing and typing state.
    pub signals: crate::service::signals::state::Signals,
    /// When the membership timers and sweeps run next.
    pub next_pass_ms: u64,
    /// When each bot's refusal of each kind (`FORBIDDEN`, `RATE_LIMITED`) was last noted in
    /// its log: one entry per window, so a looping bot cannot push its history out.
    pub bot_refusals: std::collections::HashMap<(zaun_community_protocol::ids::BotId, bool), u64>,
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
