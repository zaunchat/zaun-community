//! Emergency lockdown restrictions (specification §8.10, permissions §3.3 step 7c).

mod restrictions;

pub use restrictions::LockdownRestrictions;

use crate::bits::Permissions;

/// `restrict_expensive`: a restricted member reads only the newest this-many sequences of a
/// channel, `sequence > head − EXPENSIVE_HISTORY_DEPTH` (specification §8.10, §12). One full
/// `message.history` page.
pub const EXPENSIVE_HISTORY_DEPTH: u64 = 100;

/// `restrict_expensive`: the most members one `member.list` page returns to a restricted
/// member, who gets only the first page (specification §8.10, §12).
pub const EXPENSIVE_MEMBER_PAGE: u32 = 50;

/// Holders of any of these bits are not bound by `restrict_expensive` (specification §8.10,
/// S11): they need member lists and history to clean up after a raid.
pub const EXPENSIVE_EXEMPT: Permissions =
    Permissions::BAN_MEMBERS.union(Permissions::MANAGE_SAFETY);

/// The community's lockdown row (specification §8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lockdown {
    /// The named restrictions.
    pub restrictions: LockdownRestrictions,
    /// Expiry in ms since the epoch; the lockdown is active while `now < expires_at_ms`.
    pub expires_at_ms: u64,
    /// `newcomer_window_s` in ms: `restrict_newcomers` covers members admitted this recently.
    pub newcomer_window_ms: u64,
}

impl Lockdown {
    /// Whether the lockdown is in force at `now_ms`.
    #[must_use]
    pub const fn is_active(&self, now_ms: u64) -> bool {
        now_ms < self.expires_at_ms
    }

    /// Whether `restrict_expensive` binds a member whose community permissions are `cp` at
    /// `now_ms`: the lockdown is in force and names it, and the member is neither the owner
    /// nor a holder of [`EXPENSIVE_EXEMPT`] (the moderators who triage the raid).
    #[must_use]
    pub const fn limits_expensive(&self, is_owner: bool, cp: Permissions, now_ms: u64) -> bool {
        !is_owner
            && !cp.intersects(EXPENSIVE_EXEMPT)
            && self.is_active(now_ms)
            && self
                .restrictions
                .contains(LockdownRestrictions::RESTRICT_EXPENSIVE)
    }

    /// The whole permission mask the lockdown can remove from anyone, given the policy's
    /// newcomer mask. H3 checks a lockdown enable against this (permissions §4.6).
    #[must_use]
    pub fn max_mask(restrictions: LockdownRestrictions, newcomers: Permissions) -> Permissions {
        let mut mask = restrictions.permission_mask();
        if restrictions.contains(LockdownRestrictions::RESTRICT_NEWCOMERS) {
            mask |= newcomer_mask(newcomers);
        }
        mask
    }

    /// The mask for one member admitted at `admitted_at_ms`; empty once expired.
    #[must_use]
    pub fn mask_for(
        &self,
        admitted_at_ms: u64,
        newcomers: Permissions,
        now_ms: u64,
    ) -> Permissions {
        if !self.is_active(now_ms) {
            return Permissions::empty();
        }
        let mut mask = self.restrictions.permission_mask();
        let recent = now_ms.saturating_sub(admitted_at_ms) < self.newcomer_window_ms;
        if recent
            && self
                .restrictions
                .contains(LockdownRestrictions::RESTRICT_NEWCOMERS)
        {
            mask |= newcomer_mask(newcomers);
        }
        mask
    }
}

/// The mask `restrict_newcomers` applies: the policy's newcomer restrictions.
// permissions §3.3, specification §8.10, governance.md §9.
const fn newcomer_mask(policy: Permissions) -> Permissions {
    policy
}
