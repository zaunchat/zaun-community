//! What the bot handlers share: the viewer, the operator's policy, the owner check, the bot
//! lookup and the managed-role guard.

use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::{CommunityId, RoleId};

use crate::bot_policy::BotPolicy;
use crate::repo::{bots, roles};
use crate::service::{Ctx, ServiceError};

/// The community and whether the viewer is its owner (or the operator).
pub(crate) fn viewer(ctx: &Ctx<'_>) -> Result<(CommunityId, bool), ServiceError> {
    match ctx.operator() {
        Some(c) => Ok((c, true)),
        None => ctx.actor().map(|a| (a.community, a.is_owner)),
    }
}

/// The operator's bot policy; `UNSUPPORTED_FEATURE{feature:"bots"}` when bots are off.
pub(crate) fn policy(ctx: &Ctx<'_>) -> Result<BotPolicy, ServiceError> {
    ctx.host
        .bots
        .clone()
        .ok_or_else(|| ErrorBody::unsupported_feature("bots").into())
}

/// The community, for the owner or the operator; `FORBIDDEN` for anyone else.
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
