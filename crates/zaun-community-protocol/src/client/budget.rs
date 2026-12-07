//! The resend budget (§7.3): after an outage or a sleep every unanswered command is due at
//! once. Resends then go a few at a time, so neither the relay queue nor the host gets them all
//! in one burst; what is not sent waits for the next poll.

/// Resends at once, at most.
pub const RESEND_BURST: u32 = 8;
/// One more resend may go every this many ms.
pub const RESEND_REFILL_MS: u64 = 500;

/// A token bucket of resends.
#[derive(Debug, Clone, Copy)]
pub(super) struct ResendBudget {
    tokens: u32,
    at_ms: Option<u64>,
}

impl Default for ResendBudget {
    fn default() -> Self {
        Self {
            tokens: RESEND_BURST,
            at_ms: None,
        }
    }
}

impl ResendBudget {
    /// Takes one resend at `now_ms`, if the budget has one.
    pub(super) fn take(&mut self, now_ms: u64) -> bool {
        let at = *self.at_ms.get_or_insert(now_ms);
        let earned = now_ms.saturating_sub(at) / RESEND_REFILL_MS;
        if earned > 0 {
            let earned = u32::try_from(earned).unwrap_or(u32::MAX);
            self.tokens = self.tokens.saturating_add(earned).min(RESEND_BURST);
            self.at_ms = Some(at.saturating_add(u64::from(earned) * RESEND_REFILL_MS));
        }
        if self.tokens == 0 {
            return false;
        }
        self.tokens -= 1;
        true
    }
}
