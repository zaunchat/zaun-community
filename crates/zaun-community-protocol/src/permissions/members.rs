//! Member and membership checks (permissions §4.3, §4.5, §4.6; specification §8.3, §8.9).
//! The required bit of each command is checked by the table first.

use crate::bits::Permissions;
use crate::limits::TIMEOUT_MAX_MS;
use crate::model::MembershipState;

use super::denial::{ConflictReason, Denial, Invalid, Refusal};
use super::grants::Grant;
use super::hierarchy::{Party, Top, act_on, h1};
use super::roles::can_grant;

/// `CONFLICT{already_member}` for an admitted target, else a reason-less `CONFLICT`.
const fn wrong_state(state: MembershipState) -> Refusal {
    Refusal::Conflict(if state.is_admitted() {
        ConflictReason::AlreadyMember
    } else {
        ConflictReason::WrongState
    })
}

const fn not_self() -> Denial {
    Denial::missing(Permissions::empty())
}

/// `member.kick` and `member.ban`: not self (use `community.leave`); H1; H2.
pub fn kick_or_ban(actor: &Party, target: &Party) -> Result<(), Refusal> {
    if actor.id == target.id {
        return Err(not_self().into());
    }
    Ok(act_on(actor, target, false)?)
}

/// `member.timeout` (set or clear): H1; H2; never the owner; never a target holding
/// `ADMINISTRATOR`; `until ≤ now + 28 days`.
pub fn timeout(
    actor: &Party,
    target: &Party,
    target_is_admin: bool,
    until_ms: Option<u64>,
    now_ms: u64,
) -> Result<(), Refusal> {
    if target.is_owner {
        return Err(Denial::hierarchy().into());
    }
    act_on(actor, target, false)?;
    if target_is_admin {
        return Err(Denial::missing(Permissions::empty()).into());
    }
    match until_ms {
        Some(until) if until > now_ms.saturating_add(TIMEOUT_MAX_MS) => {
            Err(Invalid::Duration.into())
        }
        _ => Ok(()),
    }
}

/// `member.update` of a nickname: one's own needs only `CHANGE_NICKNAME` (table); another's
/// needs H1 and H2.
pub fn nickname(actor: &Party, target: &Party) -> Result<(), Refusal> {
    Ok(act_on(actor, target, true)?)
}

/// Deleting another member's message or removing their reaction: H1 only, no H2 (§4.5).
pub fn moderate_content(actor: &Party, author: &Party) -> Result<(), Refusal> {
    if actor.id == author.id {
        return Ok(());
    }
    Ok(h1(actor, author)?)
}

/// `membership.suspend`: not self; H1; H2; the target is `Probation` or `Active`.
pub fn suspend(actor: &Party, target: &Party, state: MembershipState) -> Result<(), Refusal> {
    kick_or_ban(actor, target)?;
    match state {
        MembershipState::Probation | MembershipState::Active => Ok(()),
        other => Err(wrong_state(other)),
    }
}

/// `membership.restore`: not self; H1; H2; the target is `Suspended`.
pub fn restore(actor: &Party, target: &Party, state: MembershipState) -> Result<(), Refusal> {
    kick_or_ban(actor, target)?;
    if state == MembershipState::Suspended {
        Ok(())
    } else {
        Err(wrong_state(state))
    }
}

/// `membership.approve`. A `Pending` target has no roles, so no H2; but the approver must be
/// able to assign every default role applied at approval (specification §8.9). Ending a
/// `Probation` early needs H1 and H2 (permissions §4.6).
// Specification §8.9, permissions §4.6: H4 and H3 for every default role; `MANAGE_ROLES`
// itself is not required.
pub fn approve(
    actor: &Party,
    cp: Permissions,
    target: &Party,
    state: MembershipState,
    default_roles: &[Grant<'_>],
) -> Result<(), Refusal> {
    match state {
        MembershipState::Pending => {
            for role in default_roles {
                can_grant(actor, cp, role)?;
            }
            Ok(())
        }
        MembershipState::Probation => Ok(act_on(actor, target, false)?),
        other => Err(wrong_state(other)),
    }
}

/// `membership.reject`: the target is `Pending`.
pub fn reject(state: MembershipState) -> Result<(), Refusal> {
    if state == MembershipState::Pending {
        Ok(())
    } else {
        Err(wrong_state(state))
    }
}

/// `member.unban`: `top(A) > banned_by`, the banning actor's top position recorded with the
/// ban (owner exempt; a ban the owner made is lifted only by the owner). Strict, so a
/// moderator cannot lift a ban made by a peer at the same position, its own included.
// permissions §4.3 (S4): before, any `BAN_MEMBERS` holder could lift a higher one's ban.
pub fn unban(actor: &Party, banned_by: Top) -> Result<(), Refusal> {
    if actor.is_owner || actor.top > banned_by {
        Ok(())
    } else {
        Err(Denial::hierarchy().into())
    }
}
