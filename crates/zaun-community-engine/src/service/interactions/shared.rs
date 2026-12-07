//! What the interaction handlers share: the bot actor and its own interaction.

use zaun_community_protocol::ids::InteractionId;

use crate::prelude::*;
use crate::repo::interactions;
use crate::repo::interactions::{BotRow, InteractionRow};

/// The actor, which must be a bot (`FORBIDDEN` otherwise).
pub(crate) fn bot_actor(ctx: &Ctx<'_>) -> Result<(Actor, BotRow), ServiceError> {
    let actor = ctx.actor()?.clone();
    match interactions::bot_of_member(ctx.tx, actor.community, actor.id())? {
        Some(bot) => Ok((actor, bot)),
        None => Err(ErrorBody::forbidden(None, None).into()),
    }
}

/// A message part only bots may send (§8.5 embeds, §8.14 components): when `used`, the actor
/// must be a bot, else `BAD_REQUEST{field}`.
pub(crate) fn bots_only(ctx: &Ctx<'_>, used: bool, field: &str) -> Result<(), ServiceError> {
    let actor = ctx.actor()?;
    if used && interactions::bot_of_member(ctx.tx, actor.community, actor.id())?.is_none() {
        return Err(ErrorBody::bad_request(Some(field)).into());
    }
    Ok(())
}

/// The actor's own interaction `id`, still within its 15 minutes; `NOT_FOUND` otherwise.
pub(crate) fn own_interaction(
    ctx: &Ctx<'_>,
    id: InteractionId,
) -> Result<(Actor, InteractionRow), ServiceError> {
    let (actor, bot) = bot_actor(ctx)?;
    match interactions::get(ctx.tx, actor.community, id)? {
        Some(row) if row.bot_id == bot.bot_id && ctx.now_ms < row.expires_at => Ok((actor, row)),
        _ => Err(ErrorBody::not_found().into()),
    }
}

/// `CONFLICT{invalid_state}`.
pub(crate) fn invalid_state() -> ServiceError {
    ErrorBody::conflict(Reason::InvalidState).into()
}
