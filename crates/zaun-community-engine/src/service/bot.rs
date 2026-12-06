//! Bot management (specification §8.13, ADR-0019): install, update, grant, enable, disable,
//! remove and register are the owner's (or the host operator's) alone; list and get are open
//! to every member. Routed by [`route`].

#[path = "bot_card.rs"]
mod card;
#[path = "bot_config.rs"]
mod config;
#[path = "bot_events.rs"]
mod events;
#[path = "bot_grant.rs"]
mod grant;
#[path = "bot_install.rs"]
mod install;
#[path = "bot_member.rs"]
mod member;
#[path = "bot_pkg.rs"]
mod pkg;
#[path = "bot_register.rs"]
mod register;
#[path = "bot_remove.rs"]
mod remove;
#[path = "bot_source.rs"]
mod source;
#[path = "bot_state.rs"]
mod state;
#[path = "bot_update.rs"]
mod update;

pub(crate) use card::{card_for, load_effect, manifest};
pub(crate) use config::apply_config;
pub(crate) use grant::apply_grant;
pub(crate) use install::install_package;
pub(crate) use pkg::{Package, verify as verify_package};
pub(crate) use remove::remove_row;
pub(crate) use state::{crashed, member_removed, switch};
pub(crate) use update::apply_update;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::{CommunityId, RoleId};

use super::{Ctx, Handled, ServiceError, not_yet, ok};
use crate::bot_policy::BotPolicy;
use crate::repo::{bots, roles};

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
        Command::BotList(_) => {
            let (c, owner) = viewer(ctx)?;
            let rows = bots::list(ctx.tx, c)?;
            let policy = ctx.host.bots.as_ref();
            return ok(&zaun_community_protocol::command::bot::Bots {
                bots: rows.iter().map(|r| card_for(r, policy, owner)).collect(),
            });
        }
        Command::BotGet(b) => {
            let (c, owner) = viewer(ctx)?;
            let row = found(ctx, c, b.bot_id)?;
            return ok(&card_for(&row, ctx.host.bots.as_ref(), owner));
        }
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
        Command::BotConfigure(b) => config::configure(ctx, b),
        _ => not_yet(),
    }
}

/// The community and whether the viewer is its owner (or the operator).
fn viewer(ctx: &Ctx<'_>) -> Result<(CommunityId, bool), ServiceError> {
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
