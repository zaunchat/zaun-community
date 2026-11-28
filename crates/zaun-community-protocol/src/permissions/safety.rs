//! Admission policy and lockdown checks (permissions §3.3, §4.6; specification §8.9–8.10).

use crate::bits::Permissions;
use crate::limits::LOCKDOWN_MS;

use super::denial::{Denial, Invalid, Refusal};
use super::hierarchy::{Party, Top, h3_owner_only, no_new_unknown};
use super::lockdown::{Lockdown, LockdownRestrictions};

/// Bits `newcomer_restrictions` must never contain (§3.3): newcomers always see and read.
pub const NEWCOMER_FORBIDDEN: Permissions =
    Permissions::VIEW_CHANNEL.union(Permissions::READ_MESSAGE_HISTORY);

/// Validates a new `newcomer_restrictions` mask: no `VIEW_CHANNEL` or
/// `READ_MESSAGE_HISTORY`, no newly set unknown bit.
pub fn validate_newcomer_restrictions(old: Permissions, new: Permissions) -> Result<(), Invalid> {
    if new.intersects(NEWCOMER_FORBIDDEN) {
        return Err(Invalid::NewcomerMaskHidesChannels);
    }
    no_new_unknown(old, new)
}

/// `admission.policy.update` of `newcomer_restrictions`: valid, and H3 on the bits added or
/// removed (`old XOR new ⊆ cp`; only the owner exempt, see [`h3_owner_only`]).
pub fn admission_policy_update(
    actor: &Party,
    cp: Permissions,
    old: Permissions,
    new: Permissions,
) -> Result<(), Refusal> {
    validate_newcomer_restrictions(old, new)?;
    Ok(h3_owner_only(actor, old ^ new, cp)?)
}

/// The lockdown currently in force, as lockdown management sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActiveLockdown {
    /// The enabling actor's top position, recorded at enable time.
    pub enabled_by: Top,
    /// Its whole permission mask, [`Lockdown::max_mask`].
    pub mask: Permissions,
}

/// `moderation.lockdown.enable` (also renewal and replacement): duration within 60 s – 7 days
/// and H3 on the new lockdown's mask (only the owner exempt). Enabling while one is active
/// replaces it, so the actor must also pass [`lockdown_disable`] for the active one: a lower
/// moderator cannot swap a higher one's lockdown.
///
/// `held` is the actor's community permissions **before the lockdown step**
/// ([`Resolved::before_lockdown`](super::Resolved::before_lockdown) of `cp`): timeout and
/// probation still apply, but a lockdown never prevents its own management.
pub fn lockdown_enable(
    actor: &Party,
    held: Permissions,
    restrictions: LockdownRestrictions,
    newcomer_restrictions: Permissions,
    expires_in_ms: u64,
    active: Option<ActiveLockdown>,
) -> Result<(), Refusal> {
    if let Some(active) = active {
        lockdown_disable(actor, held, active)?;
    }
    if !(LOCKDOWN_MS.0..=LOCKDOWN_MS.1).contains(&expires_in_ms) {
        return Err(Invalid::Duration.into());
    }
    let mask = Lockdown::max_mask(restrictions, newcomer_restrictions);
    Ok(h3_owner_only(actor, mask, held)?)
}

/// `moderation.lockdown.disable`: `top(A) ≥` the enabling actor's recorded top (owner
/// exempt), so a lower moderator cannot lift a higher one's lockdown, and H3 on the bits the
/// lockdown restricts, against `held` as in [`lockdown_enable`].
pub fn lockdown_disable(
    actor: &Party,
    held: Permissions,
    active: ActiveLockdown,
) -> Result<(), Refusal> {
    if !actor.is_owner && actor.top < active.enabled_by {
        return Err(Denial::hierarchy().into());
    }
    Ok(h3_owner_only(actor, active.mask, held)?)
}
