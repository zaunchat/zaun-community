//! `bot.list` (§8.13): every installed bot's card, open to every member.

use zaun_community_protocol::command::bot::Bots;

use crate::prelude::*;
use crate::repo::bots;
use crate::service::bots::card::card_for;
use crate::service::bots::shared::viewer;

/// The cards of the community's bots, as the viewer may see them.
///
/// # Errors
/// `NOT_BOUND`, SQLite errors.
pub(crate) fn list(ctx: &mut Ctx<'_>) -> Handled {
    let (c, owner) = viewer(ctx)?;
    let rows = bots::list(ctx.tx, c)?;
    let policy = ctx.host.bots.as_ref();
    ok(&Bots {
        bots: rows.iter().map(|r| card_for(r, policy, owner)).collect(),
        worlds: super::package::worlds(policy.is_some()),
    })
}
