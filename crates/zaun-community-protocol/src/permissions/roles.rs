//! Role management checks (permissions §4.2, specification §8.4). `cp` is the actor's
//! effective community permissions; the required `MANAGE_ROLES` bit is checked by the table.

use crate::bits::Permissions;
use crate::ids::RoleId;

use super::denial::{Denial, Invalid, Refusal};
use super::grants::{Grant, overrides_held};
use super::hierarchy::{Party, Top, act_on, admin_only, h3, h4, no_new_unknown, owner_only};
use super::input::Role;

/// `role.create`: H3 on the new role's bits. Returns the new role's position; the engine
/// shifts every role at or above it up by one.
///
/// Specification §8.4 and permissions §4.2 place it "directly below the actor's highest
/// role": the actor's top position
/// (the actor's role moves up), or `max_position + 1` for the owner. An actor holding no
/// role has nothing to place it below and is refused (`hierarchy`).
pub fn role_create(
    actor: &Party,
    cp: Permissions,
    permissions: Permissions,
    max_position: u32,
) -> Result<u32, Refusal> {
    no_new_unknown(Permissions::empty(), permissions)?;
    admin_only(actor, permissions)?;
    h3(actor, permissions, cp)?;
    match actor.top {
        Top::Owner => Ok(max_position.saturating_add(1)),
        Top::Position(0) => Err(Denial::hierarchy().into()),
        Top::Position(top) => Ok(top),
    }
}

/// `role.update`: H4 on the role, H3 on `old XOR new`. `@everyone` may change only its
/// permissions (`other_fields` is true when the body changes anything else).
pub fn role_update(
    actor: &Party,
    cp: Permissions,
    role: &Role,
    new_permissions: Permissions,
    other_fields: bool,
) -> Result<(), Refusal> {
    if role.id.is_everyone() && other_fields {
        return Err(Invalid::Everyone.into());
    }
    h4(actor, role.position)?;
    no_new_unknown(role.permissions, new_permissions)?;
    admin_only(actor, role.permissions ^ new_permissions)?;
    h3(actor, role.permissions ^ new_permissions, cp)?;
    Ok(())
}

/// `role.delete`: not `@everyone`; H4; H6: a role holding an owner-granted bit
/// (`MANAGE_BOTS`) is deleted only by the owner, since deleting it takes the bit away.
pub fn role_delete(actor: &Party, role: &Role) -> Result<(), Refusal> {
    if role.id.is_everyone() {
        return Err(Invalid::Everyone.into());
    }
    h4(actor, role.position)?;
    Ok(owner_only(actor, role.permissions)?)
}

/// `role.reorder`: `roles` is the community's role table, `moves` the request's
/// `(role_id, new_position)` pairs. Every role whose position changes must be below the
/// actor before and after; positions must stay unique and non-zero; `@everyone` cannot be
/// listed. The owner may move any other role.
pub fn role_reorder(actor: &Party, roles: &[Role], moves: &[(RoleId, u32)]) -> Result<(), Refusal> {
    for (i, (id, to)) in moves.iter().enumerate() {
        if id.is_everyone() {
            return Err(Invalid::Everyone.into());
        }
        if moves[..i].iter().any(|(other, _)| other == id) {
            return Err(Invalid::DuplicateRole.into());
        }
        if *to == 0 {
            return Err(Invalid::BadPosition.into());
        }
        let role = roles
            .iter()
            .find(|r| r.id == *id)
            .ok_or(Refusal::NotFound)?;
        if role.position != *to {
            h4(actor, role.position)?;
            h4(actor, *to)?;
        }
    }
    let mut positions: Vec<u32> = roles
        .iter()
        .filter(|r| !r.id.is_everyone())
        .map(|r| {
            moves
                .iter()
                .find(|(id, _)| *id == r.id)
                .map_or(r.position, |(_, to)| *to)
        })
        .collect();
    positions.sort_unstable();
    if positions.windows(2).any(|w| w[0] == w[1]) {
        return Err(Invalid::BadPosition.into());
    }
    Ok(())
}

/// `member.roles.update` for one role `grant` on `target`: H1; H2 unless self; H4 on the
/// role; when assigning, `role.permissions ⊆ cp` (H3) and the role's channel overrides held
/// ([`overrides_held`]). `@everyone` is never listed.
// SPEC: unknown bits of the role grant nothing, so the assignment check ignores them;
// otherwise no one but the owner could assign a role a newer peer extended.
pub fn member_role_change(
    actor: &Party,
    cp: Permissions,
    target: &Party,
    grant: &Grant<'_>,
    assign: bool,
) -> Result<(), Refusal> {
    let role = &grant.role;
    if role.id.is_everyone() {
        return Err(Invalid::Everyone.into());
    }
    act_on(actor, target, true)?;
    h4(actor, role.position)?;
    if assign {
        admin_only(actor, role.permissions)?;
        h3(actor, role.permissions & Permissions::KNOWN, cp)?;
        overrides_held(actor, grant.overrides)?;
    }
    Ok(())
}

/// Whether `actor` could assign `grant` right now: the check behind invitation default roles
/// and approval (permissions §4.7, specification §8.6 and §8.9). `cp` must hold
/// `MANAGE_ROLES` unless the actor is the owner.
pub fn can_assign(actor: &Party, cp: Permissions, grant: &Grant<'_>) -> Result<(), Denial> {
    if !actor.is_owner && !cp.contains(Permissions::MANAGE_ROLES) {
        return Err(Denial::missing(Permissions::MANAGE_ROLES));
    }
    can_grant(actor, cp, grant)
}

/// Hierarchy over a role being granted, without `MANAGE_ROLES`: not `@everyone`, H4, its
/// known bits held (H3) and its channel overrides held. Used by `membership.approve`
/// (specification §8.9).
pub fn can_grant(actor: &Party, cp: Permissions, grant: &Grant<'_>) -> Result<(), Denial> {
    let role = &grant.role;
    if role.id.is_everyone() {
        return Err(Denial::hierarchy());
    }
    h4(actor, role.position)?;
    admin_only(actor, role.permissions)?;
    h3(actor, role.permissions & Permissions::KNOWN, cp)?;
    overrides_held(actor, grant.overrides)
}
