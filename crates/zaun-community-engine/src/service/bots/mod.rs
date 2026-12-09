//! Bot management (specification §8.13, ADR-0019): install, update, grant, enable, disable,
//! remove, register and configure need `MANAGE_BOTS` (the owner and the host operator always
//! pass), with the hierarchy over the bot and the owner-granted rules for members; logs stay
//! the owner's; list and get are open to every member. Routed by [`route`].

pub(crate) mod card;
pub(crate) mod configure;
pub(crate) mod events;
pub(crate) mod get;
pub(crate) mod grant;
pub(crate) mod install;
pub(crate) mod list;
pub(crate) mod logs;
pub(crate) mod member;
pub(crate) mod package;
pub(crate) mod register;
pub(crate) mod remove;
pub(crate) mod shared;
pub(crate) mod source;
pub(crate) mod state;
pub(crate) mod update;

pub(crate) use card::{card_for, load_effect, manifest};
pub(crate) use configure::apply_config;
pub(crate) use grant::apply_grant;
pub(crate) use install::install_package;
pub(crate) use package::{Package, verify as verify_package, worlds};
pub(crate) use remove::remove_row;
pub(crate) use shared::{Manager, found, policy, unmanaged};
pub(crate) use state::{crashed, member_removed, revive, switch};
pub(crate) use update::apply_update;

use zaun_community_protocol::command::Command;

use crate::prelude::*;

/// Routes `bot.*` (§8.13).
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    // With bots off the owner can still see the bots and remove them; everything that would
    // run or change one needs bots on.
    match command {
        Command::BotRemove(b) => {
            return remove::remove(ctx, b.bot_id, b.delete_data.unwrap_or(true));
        }
        Command::BotList(_) => return list::list(ctx),
        Command::BotGet(b) => return get::get(ctx, b.bot_id),
        Command::BotLogs(b) => return logs::logs(ctx, b),
        _ => {}
    }
    let policy = policy(ctx)?;
    match command {
        Command::BotInstall(b) => install::install(ctx, &policy, b),
        Command::BotUpdate(b) => update::update(ctx, &policy, b),
        Command::BotGrant(b) => grant::grant(ctx, &policy, b),
        Command::BotEnable(b) => state::set_enabled(ctx, &policy, b.bot_id, true),
        Command::BotDisable(b) => state::set_enabled(ctx, &policy, b.bot_id, false),
        Command::BotRegister(b) => register::register(ctx, b),
        Command::BotConfigure(b) => configure::configure(ctx, b),
        _ => not_yet(),
    }
}
