//! `command.set` and `command.list` (§8.14).

use zaun_community_protocol::command::app::{Commands, Set};
use zaun_community_protocol::event::CommandsUpdated;
use zaun_community_protocol::ids::CommandId;

use crate::prelude::*;
use crate::repo::{app_commands, command_permissions};
use crate::service::interactions::permissions::Usage;
use crate::service::interactions::shared::bot_actor;

/// `command.set`: the bot replaces its commands; names keep their ids. Every admitted member
/// learns the new list (`command.updated`).
///
/// # Errors
/// `FORBIDDEN` for a member that is not a bot, `INTERNAL`.
pub fn set(ctx: &mut Ctx<'_>, body: &Set) -> Handled {
    let (actor, bot) = bot_actor(ctx)?;
    let before = app_commands::of_bot(ctx.tx, actor.community, bot.bot_id)?;
    let stored =
        app_commands::replace(ctx.tx, actor.community, bot.bot_id, &body.commands, || {
            CommandId::random().map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
    // Overrides follow a command's id; those of commands the list dropped go with them.
    command_permissions::prune_missing(ctx.tx, actor.community, bot.bot_id)?;
    // A bot sets its commands on every start: an unchanged list tells nobody anything.
    let changed = !same_commands(&before, &stored);
    if bot.enabled() && changed {
        let event = Event::CommandUpdated(CommandsUpdated {
            bot_id: bot.bot_id,
            commands: stored.clone(),
        });
        ctx.emit_member(&Audience::Admitted { except: None }, &event)?;
    }
    ok(&Commands { commands: stored })
}

/// Whether two lists hold the same commands, whatever their order.
fn same_commands(
    a: &[zaun_community_protocol::command::object::ApplicationCommand],
    b: &[zaun_community_protocol::command::object::ApplicationCommand],
) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// `command.list`: the commands of running bots that the member may use (§8.14 "Command
/// permissions"): in the envelope's channel, or, without one, in some channel.
///
/// # Errors
/// `NOT_FOUND` (a channel the member cannot see), `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.community()?;
    let community = ctx.cp()?;
    let (here, channel) = match ctx.envelope.channel_id {
        Some(ch) => {
            let view = ctx.visible_channel(ch)?;
            (ctx.chp(&view)?, Some(ch))
        }
        None => (community, None),
    };
    let overrides = command_permissions::of_community(ctx.tx, c)?;
    let usage = Usage {
        invoker: ctx.actor()?,
        here: &here,
        community: &community,
        channel,
    };
    let none = Vec::new();
    let mut commands = app_commands::list_enabled(ctx.tx, c)?;
    commands.retain(|def| {
        let Some(bot) = def.bot_id else { return false };
        let own = overrides.get(&(bot, def.command_id)).unwrap_or(&none);
        let bot_wide = overrides.get(&(bot, None)).unwrap_or(&none);
        usage.check(def, own, bot_wide).is_ok()
    });
    ok(&Commands { commands })
}
