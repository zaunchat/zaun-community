//! Override validation and override-edit checks (permissions §1.2, §2.2, §2.4, §4.4).

use crate::bits::Permissions;

use super::denial::{Invalid, Refusal};
use super::hierarchy::{Party, act_on, admin_only, h3, h4, no_new_unknown};
use super::input::{Override, OverrideTarget};

/// What the host does with a validated override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverrideWrite {
    /// Store the override.
    Store,
    /// `allow == 0 && deny == 0`: delete the override (tri-state `Inherit`).
    Delete,
}

/// Validates a new override value against the stored one (`old`, if any):
/// `allow & deny == 0`; no known bit outside `CHANNEL_SCOPED`; no unknown bit that `old`
/// did not already hold. Unknown bits already present pass through unchanged.
pub fn validate_override(
    old: Option<(Permissions, Permissions)>,
    allow: Permissions,
    deny: Permissions,
) -> Result<OverrideWrite, Invalid> {
    if allow.intersects(deny) {
        return Err(Invalid::AllowDenyOverlap);
    }
    // Known bits only: bitflags' `!` would truncate to known bits, so use a difference.
    if ((allow | deny) & Permissions::KNOWN).intersects(Permissions::COMMUNITY_SCOPED) {
        return Err(Invalid::NotChannelScoped);
    }
    let (old_allow, old_deny) = old.unwrap_or_default();
    no_new_unknown(old_allow, allow)?;
    no_new_unknown(old_deny, deny)?;
    if allow.is_empty() && deny.is_empty() {
        Ok(OverrideWrite::Delete)
    } else {
        Ok(OverrideWrite::Store)
    }
}

/// The target of an override as the hierarchy sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverrideSubject {
    /// A role at this position (`@everyone` is 0).
    Role(u32),
    /// A member.
    Member(Party),
}

/// One override edit in `channel.permissions.update` (or `channel.create` with initial
/// overrides). `chp` is the actor's effective permissions in that channel; `old`/`new` are
/// `(allow, deny)` with `(0, 0)` for none. A role target needs H4; a member target H1 and H2
/// unless self. H3: the changed bits must be in `chp` (owner and administrator exempt).
// Both rules (permissions §4.4): H3 on the changed bits, and specification §8.2's "may only
// allow or deny bits it has" on the known bits of the new value.
pub fn override_edit(
    actor: &Party,
    chp: Permissions,
    subject: OverrideSubject,
    old: (Permissions, Permissions),
    new: (Permissions, Permissions),
) -> Result<(), Refusal> {
    match subject {
        OverrideSubject::Role(position) => h4(actor, position)?,
        OverrideSubject::Member(target) => act_on(actor, &target, true)?,
    }
    let changed = (old.0 ^ new.0) | (old.1 ^ new.1);
    admin_only(actor, changed)?;
    h3(actor, changed, chp)?;
    h3(actor, (new.0 | new.1) & Permissions::KNOWN, chp)?;
    Ok(())
}

/// Setting `sync_with_parent = true` (§2.4): checked as an override edit from the channel's
/// own overrides to the parent's, for every target in either. `subject` maps a target to
/// its hierarchy view; `None` (a deleted role or member) is skipped.
pub fn adopt_parent(
    actor: &Party,
    chp: Permissions,
    own: &[Override],
    parent: &[Override],
    subject: impl Fn(&OverrideTarget) -> Option<OverrideSubject>,
) -> Result<(), Refusal> {
    let value = |set: &[Override], t: &OverrideTarget| {
        set.iter()
            .filter(|o| o.target == *t)
            .fold((Permissions::empty(), Permissions::empty()), |(a, d), o| {
                (a | o.allow, d | o.deny)
            })
    };
    for o in own.iter().chain(parent) {
        let (old, new) = (value(own, &o.target), value(parent, &o.target));
        if old == new {
            continue;
        }
        if let Some(s) = subject(&o.target) {
            override_edit(actor, chp, s, old, new)?;
        }
    }
    Ok(())
}
