//! Retry schedule of unanswered commands (§7.3).

use crate::envelope::ErrorBody;
use crate::limits::DAY_MS;

/// Exponential backoff: `initial_ms`, then ×`factor`, capped at `cap_ms`; give up once
/// `give_up_ms` have passed since the first send (§7.3: 2 s, ×2, 60 s, 24 h).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Delay before the first retry.
    pub initial_ms: u64,
    /// Multiplier per attempt.
    pub factor: u64,
    /// Largest delay.
    pub cap_ms: u64,
    /// Total time after which a request is abandoned.
    pub give_up_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::SPEC
    }
}

impl RetryPolicy {
    /// The §7.3 schedule.
    pub const SPEC: Self = Self {
        initial_ms: 2_000,
        factor: 2,
        cap_ms: 60_000,
        give_up_ms: DAY_MS,
    };

    /// The delay after send number `attempt` (1 = the first send): 2 s, 4 s, 8 s, … 60 s.
    #[must_use]
    pub fn delay(&self, attempt: u32) -> u64 {
        let exponent = attempt.saturating_sub(1);
        let growth = self.factor.checked_pow(exponent).unwrap_or(u64::MAX);
        self.initial_ms.saturating_mul(growth).min(self.cap_ms)
    }

    /// The next send time after send number `attempt` at `now_ms`, honouring a transient
    /// error's `retry_after_ms` (never earlier than the backoff).
    #[must_use]
    pub fn next_at(&self, now_ms: u64, attempt: u32, error: Option<&ErrorBody>) -> u64 {
        let backoff = self.delay(attempt);
        let hint = error.and_then(|e| e.extras.retry_after_ms).unwrap_or(0);
        now_ms.saturating_add(backoff.max(hint))
    }

    /// Whether a request first sent at `first_ms` is abandoned at `now_ms`.
    #[must_use]
    pub const fn expired(&self, first_ms: u64, now_ms: u64) -> bool {
        now_ms.saturating_sub(first_ms) >= self.give_up_ms
    }
}

/// Whether an error response is transient: not idempotency-recorded, so the same
/// `request_id` may be retried (§7.3: `BUSY`, `RATE_LIMITED`, `INTERNAL`,
/// `SLOWMODE_ACTIVE`).
#[must_use]
pub fn is_transient(error: &ErrorBody) -> bool {
    !error.is_recorded()
}
