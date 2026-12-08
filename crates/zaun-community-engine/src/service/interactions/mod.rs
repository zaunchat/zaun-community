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
pub(crate) mod followup;
pub(crate) mod option_values;
pub(crate) mod options;
pub(crate) mod original;
pub(crate) mod original_delete;
pub(crate) mod original_edit;
pub(crate) mod permissions;
pub(crate) mod post;
pub(crate) mod reply;
pub(crate) mod respond;
pub(crate) mod select;
pub(crate) mod shared;
pub(crate) mod submit;
pub(crate) mod timers;

use zaun_community_protocol::command::Command;

use crate::prelude::*;

/// Runs a `command.*` or `interaction.*` command.
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    use Command as C;
    match command {
        C::CommandSet(b) => commands::set(ctx, b),
        C::CommandList(_) => commands::list(ctx),
        C::CommandPermissionsGet(b) => permissions::get(ctx, b),
        C::CommandPermissionsUpdate(b) => permissions::update(ctx, b),
        C::InteractionCreate(b) => create::create(ctx, b),
        C::InteractionRespond(b) => respond::respond(ctx, b),
        C::InteractionFollowup(b) => followup::followup(ctx, b),
        C::InteractionOriginalEdit(b) => original::edit(ctx, b),
        C::InteractionOriginalDelete(b) => original_delete::delete(ctx, b.interaction_id),
        _ => Err(ErrorBody::bad_request(None).into()),
    }
}
