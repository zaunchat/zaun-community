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
}
