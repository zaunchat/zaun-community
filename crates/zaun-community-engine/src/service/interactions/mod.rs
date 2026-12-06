//! Application commands and interactions (specification §8.14).
//!
//! Decisions the specification leaves open:
//! - An interaction for a bot that is not enabled, or has no bound connection, is accepted
//!   and fails at once: `interaction.failed{reason: "bot_unavailable"}` goes to the invoker.
//! - Bot replies are the bot's messages but skip slowmode, and need `VIEW_CHANNEL` (plus
//!   `EMBED_LINKS` / `ATTACH_FILES` as `message.send`) but not `SEND_MESSAGES`.
//! - An ephemeral reply carries no attachments (it is never stored, so its files could never
//!   be downloaded): `BAD_REQUEST{field: "attachments"}`.
//! - Interactions are charged like every command (`commands`); a separate `interactions`
//!   rate category is not wired into the limiter yet.

pub(crate) mod auto_defer;
pub(crate) mod commands;
pub(crate) mod create;
pub(crate) mod deliver;
pub(crate) mod entities;
pub(crate) mod option_values;
pub(crate) mod options;
pub(crate) mod original;
pub(crate) mod original_edit;
pub(crate) mod post;
pub(crate) mod reply;
pub(crate) mod respond;
pub(crate) mod select;
pub(crate) mod submit;
pub(crate) mod timers;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::InteractionId;

use crate::repo::interactions::{self, BotRow, InteractionRow};
use crate::service::{Actor, Ctx, Handled, ServiceError};

/// Runs a `command.*` or `interaction.*` command.
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    use Command as C;
    match command {
        C::CommandSet(b) => commands::set(ctx, b),
        C::CommandList(_) => commands::list(ctx),
        C::InteractionCreate(b) => create::create(ctx, b),
        C::InteractionRespond(b) => respond::respond(ctx, b),
        C::InteractionFollowup(b) => original::followup(ctx, b),
        C::InteractionOriginalEdit(b) => original::edit(ctx, b),
        C::InteractionOriginalDelete(b) => original::delete(ctx, b.interaction_id),
        _ => Err(ErrorBody::bad_request(None).into()),
    }
}

/// The actor, which must be a bot (`FORBIDDEN` otherwise).
fn bot_actor(ctx: &Ctx<'_>) -> Result<(Actor, BotRow), ServiceError> {
    let actor = ctx.actor()?.clone();
    match interactions::bot_of_member(ctx.tx, actor.community, actor.id())? {
        Some(bot) => Ok((actor, bot)),
        None => Err(ErrorBody::forbidden(None, None).into()),
    }
}

/// The actor's own interaction `id`, still within its 15 minutes; `NOT_FOUND` otherwise.
fn own_interaction(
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
fn invalid_state() -> ServiceError {
    ErrorBody::conflict(Reason::InvalidState).into()
}
