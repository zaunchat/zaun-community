//! `command.set` and `command.list` (§8.14).

use zaun_community_protocol::command::app::{Commands, Set};
use zaun_community_protocol::event::{CommandsUpdated, Event};
use zaun_community_protocol::ids::CommandId;

use super::super::{Audience, Ctx, Handled, ok};
use super::bot_actor;
use crate::repo::app_commands;

/// `command.set`: the bot replaces its commands; names keep their ids. Every admitted member
/// learns the new list (`command.updated`).
///
/// # Errors
/// `FORBIDDEN` for a member that is not a bot, `INTERNAL`.
pub fn set(ctx: &mut Ctx<'_>, body: &Set) -> Handled {
    let (actor, bot) = bot_actor(ctx)?;
    let stored =
        app_commands::replace(ctx.tx, actor.community, bot.bot_id, &body.commands, || {
            CommandId::random().map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
    if bot.enabled() {
        let event = Event::CommandUpdated(CommandsUpdated {
            bot_id: bot.bot_id,
            commands: stored.clone(),
        });
        ctx.emit_member(&Audience::Admitted { except: None }, &event)?;
    }
    ok(&Commands { commands: stored })
}

/// `command.list`: the commands of enabled bots.
///
/// # Errors
/// `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>) -> Handled {
    let commands = app_commands::list_enabled(ctx.tx, ctx.community()?)?;
    ok(&Commands { commands })
}
