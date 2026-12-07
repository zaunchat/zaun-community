//! Retry schedule of unanswered commands (§7.3).

use crate::envelope::ErrorBody;
use crate::limits::DAY_MS;

/// The first delay after a transient error (§7.3), doubling like the backoff: the host
/// answered, so there is no answer still on its way to wait for.
const REFUSED_INITIAL_MS: u64 = 2_000;

/// Exponential backoff: `initial_ms`, then ×`factor`, capped at `cap_ms`; give up once
/// `give_up_ms` have passed since the first send (§7.3: 5 s, ×2, 60 s, 24 h). With `jitter`,
/// each wait after the first is drawn at random between `initial_ms` and that delay, so the
/// clients of a host that comes back do not all resend at the same moment; never sooner than
/// `initial_ms`, the time an answer may still be on its way.
///
/// A resend also waits until the host has been silent for `initial_ms` (at most `cap_ms`
/// longer): while its messages are still arriving, the answer is most likely among them.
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
    /// Spread each wait at random between `initial_ms` and its delay.
    pub jitter: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::SPEC
    }
}

impl RetryPolicy {
    /// The §7.3 schedule.
    pub const SPEC: Self = Self {
        initial_ms: 5_000,
        factor: 2,
        cap_ms: 60_000,
        give_up_ms: DAY_MS,
        jitter: true,
    };

    /// [`RetryPolicy::SPEC`] without jitter: every wait exactly its delay (tests).
    pub const EXACT: Self = Self {
        jitter: false,
        ..Self::SPEC
    };

    /// The delay after send number `attempt` (1 = the first send): 5 s, 10 s, 20 s, 40 s,
    /// then 60 s.
    #[must_use]
    pub fn delay(&self, attempt: u32) -> u64 {
        let exponent = attempt.saturating_sub(1);
        let growth = self.factor.checked_pow(exponent).unwrap_or(u64::MAX);
        self.initial_ms.saturating_mul(growth).min(self.cap_ms)
    }

    /// The delay after a transient error on send number `attempt`: 2 s, 4 s, 8 s, … 60 s,
    /// never longer than [`RetryPolicy::delay`].
    #[must_use]
    pub fn refused_delay(&self, attempt: u32) -> u64 {
        let exponent = attempt.saturating_sub(1);
        let growth = self.factor.checked_pow(exponent).unwrap_or(u64::MAX);
        REFUSED_INITIAL_MS
            .saturating_mul(growth)
            .min(self.cap_ms)
            .min(self.delay(attempt))
    }

    /// The next send time after send number `attempt` at `now_ms`: the backoff, or after a
    /// transient `error` its [`RetryPolicy::refused_delay`] or, if later, its
    /// `retry_after_ms`.
    #[must_use]
    pub fn next_at(&self, now_ms: u64, attempt: u32, error: Option<&ErrorBody>) -> u64 {
        let wait = match error {
            None if self.jitter => {
                let delay = self.delay(attempt);
                let spread = delay.saturating_sub(self.initial_ms);
                self.initial_ms.min(delay).saturating_add(jitter(spread))
            }
            None => self.delay(attempt),
            Some(e) => self
                .refused_delay(attempt)
                .max(e.extras.retry_after_ms.unwrap_or(0)),
        };
        now_ms.saturating_add(wait)
    }

    /// Whether a resend due at `due_ms` goes out at `now_ms`, the host last heard at
    /// `heard_ms`: once the host has been silent for `initial_ms`, or `cap_ms` after it was
    /// due, whatever the host is sending.
    #[must_use]
    pub const fn resend_now(&self, due_ms: u64, heard_ms: Option<u64>, now_ms: u64) -> bool {
        if now_ms < due_ms {
            return false;
        }
        let quiet = match heard_ms {
            Some(heard) => now_ms.saturating_sub(heard) >= self.initial_ms,
            None => true,
        };
        quiet || now_ms.saturating_sub(due_ms) >= self.cap_ms
    }

    /// Whether a request first sent at `first_ms` is abandoned at `now_ms`.
    #[must_use]
    pub const fn expired(&self, first_ms: u64, now_ms: u64) -> bool {
        now_ms.saturating_sub(first_ms) >= self.give_up_ms
    }
}

/// A random wait in `0..max` ms (half of it if the OS random generator fails).
#[must_use]
pub fn jitter(max: u64) -> u64 {
    let mut bytes = [0u8; 8];
    if crate::ids::fill_random(&mut bytes).is_err() || max == 0 {
        return max / 2;
    }
    u64::from_le_bytes(bytes) % max
}

/// Whether an error response is transient: not idempotency-recorded, so the same
/// `request_id` may be retried (§7.3: `BUSY`, `RATE_LIMITED`, `INTERNAL`,
/// `SLOWMODE_ACTIVE`).
#[must_use]
pub fn is_transient(error: &ErrorBody) -> bool {
    !error.is_recorded()
}
