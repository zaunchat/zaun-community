//! The result of one resolution, with enough provenance to explain a denial.

use crate::bits::Permissions;

use super::unrestricted::with_dependants;
use crate::permissions::denial::{Denial, DenialReason};

/// The masks each step 7 restriction removed, in application order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Steps {
    /// 7a: everything but `TIMEOUT_KEEP` while timed out.
    pub timeout: Permissions,
    /// 7b: the newcomer mask during probation and the waiting-period mask.
    pub probation: Permissions,
    /// 7c: the active lockdown's mask for this member.
    pub lockdown: Permissions,
    /// 7d: `LOCK_MASK` when the channel flag applies.
    pub lock: Permissions,
}

/// One resolved permission set (`cp` or `chp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved {
    /// The effective permissions after step 7. Always a subset of `KNOWN`.
    pub effective: Permissions,
    /// The grants of steps 1–6 (after dependencies), before any restriction.
    pub grants: Permissions,
    /// The permissions after steps 7a–7b but before the lockdown (7c) and the `locked` flag
    /// (7d). H3 for lockdown management compares against this, so a lockdown never prevents
    /// its own management.
    pub before_lockdown: Permissions,
    /// What each restriction removed.
    pub steps: Steps,
    /// Whether step 7a applied.
    pub timed_out: bool,
    /// Whether the waiting period applied.
    pub waiting: bool,
}

impl Resolved {
    /// A result with no restriction (owner, or a member the state gate zeroes).
    #[must_use]
    pub fn unrestricted(p: Permissions) -> Self {
        Self {
            effective: p,
            grants: p,
            before_lockdown: p,
            steps: Steps::default(),
            timed_out: false,
            waiting: false,
        }
    }

    /// Whether every bit of `bits` is effective.
    #[must_use]
    pub const fn has(&self, bits: Permissions) -> bool {
        self.effective.contains(bits)
    }

    /// `Ok` when every bit of `bits` is effective, else a denial naming the missing bits.
    pub fn require(&self, bits: Permissions) -> Result<(), Denial> {
        let missing = bits - self.effective;
        if missing.is_empty() {
            Ok(())
        } else {
            Err(self.explain(missing))
        }
    }

    /// `Ok` when at least one bit of `bits` is effective (or `bits` is empty).
    pub fn require_any(&self, bits: Permissions) -> Result<(), Denial> {
        if bits.is_empty() || self.effective.intersects(bits) {
            Ok(())
        } else {
            Err(self.explain(bits))
        }
    }

    /// Attributes missing bits to a restriction. A reason is given only when the
    /// restrictions are the whole cause (every missing bit was granted); then it names the
    /// first step, in order 7a–7d, that removed one of them or its prerequisite.
    #[must_use]
    pub fn explain(&self, missing: Permissions) -> Denial {
        if !self.grants.contains(missing) {
            return Denial::missing(missing);
        }
        let s = &self.steps;
        let order = [
            (s.timeout, DenialReason::Timeout),
            (s.probation, DenialReason::Probation),
            (s.lockdown, DenialReason::Lockdown),
            (s.lock, DenialReason::ChannelLocked),
        ];
        let reason = order
            .into_iter()
            .find(|(mask, _)| with_dependants(*mask).intersects(missing))
            .map(|(_, r)| r);
        Denial { missing, reason }
    }
}
