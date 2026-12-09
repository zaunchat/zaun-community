//! What the bot handlers share: the viewer, the operator's policy, who manages bots, the bot
//! lookup and the managed-role guard.

use zaun_community_protocol::command::object::Grants;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::{Denial, Party, Top, act_on, admin_only, h3, h4};

use crate::bot_policy::BotPolicy;
use crate::prelude::*;
use crate::repo::{bots, roles};

/// The community and whether the viewer manages its bots: the owner, the operator, or a member
/// (not a bot) holding `MANAGE_BOTS`. A manager's card shows the manifest's whole request.
pub(crate) fn viewer(ctx: &Ctx<'_>) -> Result<(CommunityId, bool), ServiceError> {
    match ctx.operator() {
        Some(c) => Ok((c, true)),
        None => {
            let a = ctx.actor()?;
            let manages = a.is_owner
                || (a.member.bot_id.is_none()
                    && ctx.cp()?.effective.contains(Permissions::MANAGE_BOTS));
            Ok((a.community, manages))
        }
    }
}

/// Who manages the community's bots in this command (specification §8.13 "Who manages
/// bots"): the owner or the operator without further checks, or a member holding
/// `MANAGE_BOTS`, whom the hierarchy and the owner-granted capabilities bind.
pub(crate) enum Manager {
    /// The owner, or the host operator acting for the community.
    Owner(CommunityId),
    /// A member holding `MANAGE_BOTS`, with its hierarchy and `cp`.
    Member {
        c: CommunityId,
        party: Party,
        cp: Permissions,
    },
}

/// The manager of this command; `FORBIDDEN{missing: MANAGE_BOTS}` for anyone else, and plain
/// `FORBIDDEN` for a bot, which never manages bots whatever its roles hold.
pub(crate) fn manager(ctx: &Ctx<'_>) -> Result<Manager, ServiceError> {
    if let Some(c) = ctx.operator() {
        return Ok(Manager::Owner(c));
    }
    let actor = ctx.actor()?;
    if actor.is_owner {
        return Ok(Manager::Owner(actor.community));
    }
    if actor.member.bot_id.is_some() {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let cp = ctx.require(None, false, Permissions::empty())?;
    Ok(Manager::Member {
        c: actor.community,
        party: ctx.party()?,
        cp: cp.effective,
    })
}

impl Manager {
    /// The community.
    pub(crate) const fn community(&self) -> CommunityId {
        match self {
            Self::Owner(c) | Self::Member { c, .. } => *c,
        }
    }

    /// H1 and H2 over member `m` (a bot's member, or the member `bot.register` marks): a
    /// manager acts only on bots below its top position, as on any member.
    pub(crate) fn over(&self, ctx: &Ctx<'_>, m: MemberId) -> Result<(), ServiceError> {
        let Self::Member { c, party, .. } = self else {
            return Ok(());
        };
        let target = Actor::load(ctx.tx, *c, m, ctx.now_ms)?.map_or(
            Party {
                id: m,
                is_owner: false,
                is_admin: false,
                top: Top::Position(0),
            },
            |a| a.party(ctx.now_ms),
        );
        act_on(party, &target, false).map_err(|d| ctx.deny(&d))
    }

    /// H4 on the managed role's position at install (default 1, directly above `@everyone`).
    pub(crate) fn place(&self, ctx: &Ctx<'_>, position: Option<u32>) -> Result<(), ServiceError> {
        match self {
            Self::Owner(_) => Ok(()),
            Self::Member { party, .. } => {
                // The host places it at 1 at least (`managed_role`).
                h4(party, position.unwrap_or(1).max(1)).map_err(|d| ctx.deny(&d))
            }
        }
    }

    /// `grants` narrowed to what this manager may hand out: a member's held bits (all known
    /// bits for an administrator, H3), never `KEEP_FILES` without `ADMINISTRATOR` (H5) or
    /// `MANAGE_BOTS` (H6), and no owner-granted capability.
    pub(crate) fn narrow(&self, grants: Grants) -> Grants {
        let Self::Member { party, cp, .. } = self else {
            return grants;
        };
        let held = if party.is_admin {
            Permissions::KNOWN
        } else {
            *cp - Permissions::ADMIN_GRANTED
        };
        Grants {
            permissions: grants.permissions & (held - Permissions::OWNER_GRANTED),
            capabilities: grants.capabilities.without_owner_granted(),
        }
    }

    /// Whether this manager may change a bot's grants from `old` to `new`: the changed bits
    /// pass H6, H5 and H3 as on a role, and no owner-granted capability is added (taking one
    /// away is allowed).
    pub(crate) fn may_grant(
        &self,
        ctx: &Ctx<'_>,
        old: &Grants,
        new: &Grants,
    ) -> Result<(), ServiceError> {
        let Self::Member { party, cp, .. } = self else {
            return Ok(());
        };
        let changed = (old.permissions ^ new.permissions) & Permissions::KNOWN;
        admin_only(party, changed)
            .and_then(|()| h3(party, changed, *cp))
            .map_err(|d| ctx.deny(&d))?;
        let added = new.capabilities.owner_granted();
        if added.within(&old.capabilities.owner_granted()) {
            Ok(())
        } else {
            Err(ctx.deny(&Denial::hierarchy()))
        }
    }
}

/// The operator's bot policy; `UNSUPPORTED_FEATURE{feature:"bots"}` when bots are off.
pub(crate) fn policy(ctx: &Ctx<'_>) -> Result<BotPolicy, ServiceError> {
    ctx.host
        .bots
        .clone()
        .ok_or_else(|| ErrorBody::unsupported_feature("bots").into())
}

/// The community, for the owner or the operator; `FORBIDDEN` for anyone else: `bot.logs`,
/// which stays the owner's (a bot may log message content it saw).
pub(crate) fn owner_community(ctx: &Ctx<'_>) -> Result<CommunityId, ServiceError> {
    if let Some(c) = ctx.operator() {
        return Ok(c);
    }
    let actor = ctx.actor()?;
    if actor.is_owner {
        Ok(actor.community)
    } else {
        Err(ErrorBody::forbidden(None, None).into())
    }
}

/// Bot `bot`, or `NOT_FOUND`.
pub(crate) fn found(
    ctx: &Ctx<'_>,
    c: CommunityId,
    bot: zaun_community_protocol::ids::BotId,
) -> Result<bots::BotRow, ServiceError> {
    Ok(bots::get(ctx.tx, c, bot)?.ok_or_else(ErrorBody::not_found)?)
}

/// `CONFLICT{invalid_state}` when any of `ids` is a bot's managed role (permissions §2.1).
///
/// # Errors
/// That conflict; `NOT_BOUND`; SQLite errors.
pub(crate) fn unmanaged(ctx: &Ctx<'_>, ids: &[RoleId]) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    for id in ids {
        if roles::get(ctx.tx, c, *id)?.is_some_and(|r| r.managed_by.is_some()) {
            return Err(ErrorBody::conflict(Reason::InvalidState).into());
        }
    }
    Ok(())
}
