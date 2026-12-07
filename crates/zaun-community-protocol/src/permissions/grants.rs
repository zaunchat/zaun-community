//! What granting a role hands out beyond its community bits: its channel overrides
//! (permissions §4.2, §4.7; specification §8.3, §8.6, §8.9).
//!
//! A role `R` grants `R.permissions` community-wide **and** whatever its overrides allow (or
//! deny) in each channel. Assigning `R` therefore needs, besides `R.permissions ⊆ cp(A)`,
//! for every channel `ch` where an override of `R` is in effect:
//! `(allow | deny) ⊆ chp(A, ch)`, over the bits that apply to `ch`'s kind (§1.3): a
//! category's text bits act only in its synced children, which are checked as channels of
//! their own. The engine supplies those overrides with the actor's `chp` in each channel;
//! this module only compares bits.

use crate::bits::Permissions;
use crate::model::ChannelKind;

use super::denial::Denial;
use super::hierarchy::{Party, admin_only};
use super::input::Role;
use super::resolve::applicable;

/// One override of the granted role, in a channel where it is in effect, with the actor's
/// permissions there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelOverride {
    /// Bits the override allows.
    pub allow: Permissions,
    /// Bits the override denies.
    pub deny: Permissions,
    /// The channel's kind: only the bits applicable to it are compared (§1.3).
    pub kind: ChannelKind,
    /// `chp(A, ch)` of the actor in that channel.
    pub chp: Permissions,
}

/// A role being granted, with its overrides in effect across the community's channels
/// (a category's own, and each channel's effective set: the parent's while synced).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Grant<'a> {
    /// The role.
    pub role: Role,
    /// Its overrides, one per channel where one is in effect.
    pub overrides: &'a [ChannelOverride],
}

impl From<Role> for Grant<'static> {
    /// A role without any channel override.
    fn from(role: Role) -> Self {
        Self {
            role,
            overrides: &[],
        }
    }
}

/// Whether `actor` holds, in each channel, every known bit applicable to the channel's kind
/// that the role's override there allows or denies. The owner and `ADMINISTRATOR` holders are
/// exempt (granting, as H3).
///
/// # Errors
/// `FORBIDDEN{reason: "hierarchy"}` for the first channel where it does not.
// permissions §4.2 (F2): without it a moderator could assign itself a lower role whose
// override opens a channel it cannot see.
pub fn overrides_held(actor: &Party, overrides: &[ChannelOverride]) -> Result<(), Denial> {
    if actor.is_owner || actor.is_admin {
        return Ok(());
    }
    // H5: a role whose override allows or denies `KEEP_FILES` is granted by admins only.
    for o in overrides {
        admin_only(actor, o.allow | o.deny)?;
    }
    let outside = |o: &ChannelOverride| {
        let bits = (o.allow | o.deny) & Permissions::KNOWN & applicable(o.kind);
        !(bits - (o.chp & Permissions::KNOWN)).is_empty()
    };
    if overrides.iter().any(outside) {
        Err(Denial::hierarchy())
    } else {
        Ok(())
    }
}
