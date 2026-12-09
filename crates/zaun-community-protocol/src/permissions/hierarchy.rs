//! The management hierarchy primitives H1–H6 (permissions §4.1).
//!
//! Every check here is additional to the command's required bit (§6) and passes for the owner.

use crate::bits::Permissions;
use crate::ids::MemberId;

use super::denial::{Denial, Invalid};
use super::input::Role;

/// A member's top position (§2.1). The owner is above every role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Top {
    /// The highest position among the member's roles; 0 with none.
    Position(u32),
    /// The owner: +∞.
    Owner,
}

impl Top {
    /// `top(m)`: +∞ for the owner, else the highest role position (0 with no role).
    #[must_use]
    pub fn of(is_owner: bool, roles: &[Role]) -> Self {
        if is_owner {
            Self::Owner
        } else {
            Self::Position(roles.iter().map(|r| r.position).max().unwrap_or(0))
        }
    }

    /// Whether a role at `position` is strictly below this top (H4's comparison).
    #[must_use]
    pub const fn above(self, position: u32) -> bool {
        match self {
            Self::Owner => true,
            Self::Position(top) => position < top,
        }
    }
}

/// An actor or target member as the hierarchy sees it. Build it with
/// [`Resolver::party`](super::Resolver::party).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Party {
    /// The member id.
    pub id: MemberId,
    /// Whether this is the owner bound in the current descriptor.
    pub is_owner: bool,
    /// Whether the member holds `ADMINISTRATOR` (exempt from H3 only).
    pub is_admin: bool,
    /// The member's top position.
    pub top: Top,
}

/// H1: nobody acts on the owner, except the owner on themself.
pub fn h1(actor: &Party, target: &Party) -> Result<(), Denial> {
    if target.is_owner && !(actor.is_owner && actor.id == target.id) {
        Err(Denial::hierarchy())
    } else {
        Ok(())
    }
}

/// H2: acting on another member requires `top(T) < top(A)`; equal positions block and
/// `ADMINISTRATOR` does not lift it. The owner passes.
pub fn h2(actor: &Party, target: &Party) -> Result<(), Denial> {
    if actor.is_owner || target.top < actor.top {
        Ok(())
    } else {
        Err(Denial::hierarchy())
    }
}

/// H1 then H2, with H2 skipped when the actor targets themself and `self_ok` is set.
pub fn act_on(actor: &Party, target: &Party, self_ok: bool) -> Result<(), Denial> {
    h1(actor, target)?;
    if self_ok && actor.id == target.id {
        Ok(())
    } else {
        h2(actor, target)
    }
}

/// H3: every changed bit must be held (`changed ⊆ held`, `held` being `cp` or `chp`).
///
/// The owner and `ADMINISTRATOR` holders are exempt: permissions.md says H3 never blocks an
/// administrator, and specification §8 exempts them explicitly.
// permissions §4.1: the exemption holds even when step 7 removed bits from an admin's `cp`.
pub fn h3(actor: &Party, changed: Permissions, held: Permissions) -> Result<(), Denial> {
    let missing = changed - (held & Permissions::KNOWN);
    if actor.is_owner || actor.is_admin || missing.is_empty() {
        Ok(())
    } else {
        Err(Denial::missing(missing))
    }
}

/// H5: bits of [`Permissions::ADMIN_GRANTED`] (`KEEP_FILES`) change, in a role's bits, an
/// override, or a role being assigned, only by the owner or an `ADMINISTRATOR` holder,
/// whatever else the actor holds. Refused as `FORBIDDEN{missing: ADMINISTRATOR}`.
///
/// It also applies H6 ([`owner_only`]) first, so every path that hands out bits checks both.
pub fn admin_only(actor: &Party, changed: Permissions) -> Result<(), Denial> {
    owner_only(actor, changed)?;
    if actor.is_owner || actor.is_admin || (changed & Permissions::ADMIN_GRANTED).is_empty() {
        Ok(())
    } else {
        Err(Denial::missing(Permissions::ADMINISTRATOR))
    }
}

/// H6: bits of [`Permissions::OWNER_GRANTED`] (`MANAGE_BOTS`) change, in a role's bits or a
/// role being granted, only by the owner: not by an `ADMINISTRATOR` holder, nor by a holder of
/// the bit itself. Refused as `FORBIDDEN{reason: "hierarchy"}` (the owner is above everyone).
pub fn owner_only(actor: &Party, changed: Permissions) -> Result<(), Denial> {
    if actor.is_owner || (changed & Permissions::OWNER_GRANTED).is_empty() {
        Ok(())
    } else {
        Err(Denial::hierarchy())
    }
}

/// H3 where only the owner is exempt: restriction masks (`newcomer_restrictions`, a lockdown's
/// mask), for which permissions.md §4.6 says "owner exempt" and the specification is silent.
/// So an administrator in probation cannot lift the newcomer mask that binds it (7b).
pub fn h3_owner_only(actor: &Party, changed: Permissions, held: Permissions) -> Result<(), Denial> {
    h3(
        &Party {
            is_admin: false,
            ..*actor
        },
        changed,
        held,
    )
}

/// H4: a role is manageable only strictly below the actor's top; the owner is exempt.
pub fn h4(actor: &Party, position: u32) -> Result<(), Denial> {
    if actor.top.above(position) {
        Ok(())
    } else {
        Err(Denial::hierarchy())
    }
}

/// §1.2: a command may not set an unknown bit that `old` did not already hold.
pub fn no_new_unknown(old: Permissions, new: Permissions) -> Result<(), Invalid> {
    let unknown = new - Permissions::KNOWN;
    if (unknown - old).is_empty() {
        Ok(())
    } else {
        Err(Invalid::SetsUnknownBits)
    }
}
