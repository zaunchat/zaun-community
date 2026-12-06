//! Invitations without escalation (permissions §4.7, specification §8.6 and §8.9).

use crate::bits::Permissions;
use crate::ids::RoleId;
use crate::model::MembershipState;

use super::denial::{Denial, DenialReason, Invalid, Refusal};
use super::grants::Grant;
use super::hierarchy::Party;
use super::roles::can_assign;

/// The admission policy's `invite_creation` rule (specification §8.9).
// `trusted` (governance.md §5, P1) is not a v1 value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InviteCreation {
    /// Anyone with `CREATE_INVITE`, `Probation` members included.
    Permission,
    /// `Active` members with `CREATE_INVITE`.
    Active,
    /// Only members with `MANAGE_INVITES` (and `CREATE_INVITE`).
    Moderators,
}

impl InviteCreation {
    /// Parses the wire tag.
    #[must_use]
    pub fn from_wire(tag: &str) -> Option<Self> {
        match tag {
            "permission" => Some(Self::Permission),
            "active" => Some(Self::Active),
            "moderators" => Some(Self::Moderators),
            _ => None,
        }
    }
}

/// The parts of an `invite.create` body the checks need.
#[derive(Debug, Clone, Copy)]
pub struct InviteRequest<'a> {
    /// The policy's `invite_creation` rule.
    pub rule: InviteCreation,
    /// The roles named by `default_role_ids`, joined from the role table, with their
    /// channel overrides.
    pub default_roles: &'a [Grant<'a>],
    /// `requires_approval`.
    pub requires_approval: bool,
    /// `pre_approved`.
    pub pre_approved: bool,
    /// Whether `admission_overrides` (if any) are all at least as strict as the policy;
    /// the engine compares the fields.
    pub overrides_stricter: bool,
}

/// `invite.create` beyond `CREATE_INVITE` itself (checked by the table in the right scope):
/// the `invite_creation` rule, default roles the actor could assign, stricter-only admission
/// overrides, and `pre_approved` needing `APPROVE_MEMBERS` and excluding `requires_approval`.
pub fn invite_create(
    actor: &Party,
    state: MembershipState,
    cp: Permissions,
    req: &InviteRequest<'_>,
) -> Result<(), Refusal> {
    match req.rule {
        InviteCreation::Permission => {}
        // SPEC: no reason is specified for a Probation member refused by the `active` rule;
        // `probation` is the cause, so it is reported.
        InviteCreation::Active if !actor.is_owner && state != MembershipState::Active => {
            return Err(Denial {
                missing: Permissions::empty(),
                reason: Some(DenialReason::Probation),
            }
            .into());
        }
        InviteCreation::Active => {}
        InviteCreation::Moderators
            if !actor.is_owner && !cp.contains(Permissions::MANAGE_INVITES) =>
        {
            return Err(Denial::missing(Permissions::MANAGE_INVITES).into());
        }
        InviteCreation::Moderators => {}
    }
    if req.pre_approved && req.requires_approval {
        return Err(Invalid::PreApprovedWithApproval.into());
    }
    if !req.overrides_stricter {
        return Err(Invalid::LooserAdmission.into());
    }
    if req.pre_approved && !actor.is_owner && !cp.contains(Permissions::APPROVE_MEMBERS) {
        return Err(Denial::missing(Permissions::APPROVE_MEMBERS).into());
    }
    for grant in req.default_roles {
        if grant.role.id.is_everyone() {
            return Err(Invalid::Everyone.into());
        }
        can_assign(actor, cp, grant)?;
    }
    Ok(())
}

/// At redemption, the default roles the issuer could still assign now (bits and channel
/// overrides, both against the issuer's permissions now); the rest are
/// dropped, never granted (permissions §4.7, specification §8.6). A deleted role is simply
/// absent from `roles`. An issuer who left or was banned resolves to an empty `cp`.
// The invitation itself stays valid (permissions §4.7, governance.md §6).
pub fn redeemable_roles<'r>(
    issuer: &'r Party,
    issuer_cp: Permissions,
    roles: &'r [Grant<'r>],
) -> impl Iterator<Item = RoleId> + 'r {
    roles
        .iter()
        .filter(move |g| can_assign(issuer, issuer_cp, g).is_ok())
        .map(|g| g.role.id)
}
