//! In-memory token buckets (governance.md §10, `schema.md` "Rate limits"), as the generic
//! cell rate algorithm: one timestamp per bucket, integer arithmetic, no background refill.

/// A limit: at most `burst` tokens per `window_ms`, refilled evenly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// Tokens available at once (and per window).
    pub burst: u32,
    /// The window over which `burst` tokens refill, ms.
    pub window_ms: u64,
}

impl Rule {
    /// A rule of `burst` tokens per `window_ms`.
    #[must_use]
    pub const fn new(burst: u32, window_ms: u64) -> Self {
        Self { burst, window_ms }
    }

    /// This rule with its burst scaled to `pct` percent (at least 1 token), over the same
    /// window: a member's standing (`trust.rs`) loosens or tightens its own buckets.
    #[must_use]
    pub const fn scaled(self, pct: u16) -> Self {
        if pct == 100 {
            return self;
        }
        let burst = (self.burst as u64 * pct as u64 / 100) as u32;
        Self {
            burst: if burst == 0 { 1 } else { burst },
            window_ms: self.window_ms,
        }
    }

    /// Microseconds per token.
    const fn interval_us(self) -> u64 {
        let burst = if self.burst == 0 {
            1
        } else {
            self.burst as u64
        };
        self.window_ms.saturating_mul(1000) / burst
    }
}

/// One bucket: the theoretical arrival time of the next token, µs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bucket {
    tat_us: u64,
}

impl Bucket {
    /// Taking `n` tokens at `now_ms` under `rule`: the bucket after, or how long to wait (ms).
    ///
    /// # Errors
    /// The `retry_after_ms` when the tokens are not available.
    pub fn take(self, rule: Rule, n: u32, now_ms: u64) -> Result<Self, u64> {
        let now = now_ms.saturating_mul(1000);
        let tat = self.tat_us.max(now);
        let next = tat.saturating_add(u64::from(n).saturating_mul(rule.interval_us()));
        let window = rule.window_ms.saturating_mul(1000);
        let ahead = next - now;
        if rule.burst == 0 || ahead > window {
            let wait_us = ahead.saturating_sub(window).max(1);
            return Err(wait_us.div_ceil(1000).max(1));
        }
        Ok(Self { tat_us: next })
    }

    /// Takes `n` tokens whatever is left (a cost known only after the command ran, or a
    /// penalty): the bucket may go up to one window into debt, never further.
    #[must_use]
    pub fn force(self, rule: Rule, n: u32, now_ms: u64) -> Self {
        let now = now_ms.saturating_mul(1000);
        let tat = self.tat_us.max(now);
        let next = tat.saturating_add(u64::from(n).saturating_mul(rule.interval_us()));
        let ceiling = now.saturating_add(rule.window_ms.saturating_mul(2000));
        Self {
            tat_us: next.min(ceiling),
        }
    }

    /// How much of the burst is in use at `now_ms`, in per mille (0 = full bucket, 1 000 =
    /// empty).
    #[must_use]
    pub fn used_permille(self, rule: Rule, now_ms: u64) -> u32 {
        let now = now_ms.saturating_mul(1000);
        let ahead = self.tat_us.saturating_sub(now);
        let window = rule.window_ms.saturating_mul(1000).max(1);
        u32::try_from(ahead.saturating_mul(1000) / window)
            .unwrap_or(u32::MAX)
            .min(1000)
    }

    /// Whether the bucket is full again at `now_ms` (it can be forgotten).
    #[must_use]
    pub const fn idle(self, now_ms: u64) -> bool {
        self.tat_us <= now_ms.saturating_mul(1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_refill() {
        let rule = Rule::new(3, 3_000);
        let mut b = Bucket::default();
        for _ in 0..3 {
            b = b.take(rule, 1, 10_000).unwrap();
        }
        assert_eq!(b.take(rule, 1, 10_000), Err(1_000));
        b = b.take(rule, 1, 11_000).unwrap();
        assert!(b.take(rule, 1, 11_000).is_err());
        assert!(!b.idle(13_000) && b.idle(14_000));
        assert!(Bucket::default().take(rule, 4, 0).is_err());
        assert!(Bucket::default().take(Rule::new(0, 1), 1, 0).is_err());
    }

    #[test]
    fn scaling_loosens_and_tightens_the_burst_but_never_below_one() {
        let rule = Rule::new(120, 60_000);
        assert_eq!(rule.scaled(50), Rule::new(60, 60_000));
        assert_eq!(rule.scaled(200), Rule::new(240, 60_000));
        assert_eq!(Rule::new(1, 1_000).scaled(25), Rule::new(1, 1_000));
    }

    #[test]
    fn a_forced_debit_makes_later_takes_wait_but_is_capped() {
        let rule = Rule::new(10, 1_000);
        let b = Bucket::default().force(rule, 15, 0);
        assert_eq!(b.used_permille(rule, 0), 1_000);
        assert!(b.take(rule, 1, 0).is_err());
        assert!(b.take(rule, 1, 600).is_ok());
        let capped = Bucket::default().force(rule, 1_000_000, 0);
        assert!(capped.take(rule, 1, 1_100).is_ok());
        assert_eq!(Bucket::default().used_permille(rule, 5), 0);
    }
}
