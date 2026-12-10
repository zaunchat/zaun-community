//! The engine's in-memory abuse state: the layered rate limiter (ADR-0016 §7, specification
//! §12) and the ephemeral signal state (§10.5). Neither is persisted; the admission and
//! creation quotas that must survive a restart live in `rate_counters`.

use crate::Engine;
use crate::service::ratelimit::abuse::{AbuseConfig, Preset};
use crate::service::ratelimit::rules::Rules;

/// The limiter, the signal state and the next membership-timer pass.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Token buckets by scope and category, and the abuse state.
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
    /// `<scope>.<category>` (scope `connection`, `member`, `member_bytes` (MiB),
    /// `invite`, `channel`, `community`, `community_bytes` (MiB), `probation` (by default a
    /// quarter of `community`) or `host`; category as in §11 `RATE_LIMITED`, e.g.
    /// `member.messages`), `quota.<scope>` for a persisted quota (`community_create_host`,
    /// `admission_invite`, `membership_request_host`) or `host.connections` (new connections).
    /// Returns `false` for an unknown name. Limits are configuration and are not persisted.
    pub fn set_rate_limit(&mut self, name: &str, burst: u32, window_ms: u64) -> bool {
        let known = self.guard.limiter.set(name, burst, window_ms);
        self.publish_rate_hints();
        known
    }

    /// Starts again from preset `name` (`small`, `default`, `large`, `strict`): its rules and
    /// abuse settings replace the ones in force. Returns `false` for an unknown name.
    pub fn set_rate_preset(&mut self, name: &str) -> bool {
        let Some(p) = Preset::named(name) else {
            return false;
        };
        self.guard.limiter.rules = Rules::preset(p);
        self.guard.limiter.abuse = p.abuse();
        self.publish_rate_hints();
        true
    }

    /// The abuse settings in force (`ratelimit/abuse.rs`).
    #[must_use]
    pub fn abuse_config(&self) -> AbuseConfig {
        self.guard.limiter.abuse
    }

    /// Replaces the abuse settings.
    pub fn set_abuse_config(&mut self, cfg: AbuseConfig) {
        self.guard.limiter.abuse = cfg;
        self.publish_rate_hints();
    }

    /// The transport's input queue is `permille` full (the host's load, §12 shedding).
    pub fn set_backlog(&mut self, permille: u32) {
        let now = self.clock.now_ms();
        self.guard.limiter.set_backlog(permille, now);
    }

    /// The rate limiter's report for the operator since the last call (`ratelimit/stats.rs`):
    /// one line of counts and ids, never content; `None` when nothing was refused.
    pub fn take_rate_report(&mut self) -> Option<String> {
        self.guard.limiter.stats.report()
    }

    /// What `session.welcome.limits.rate` reports from now on.
    fn publish_rate_hints(&self) {
        let mut hints = self.host.rate.borrow_mut();
        hints.map = self.guard.limiter.rules.hints();
        hints.abuse = self.guard.limiter.abuse;
    }
}
