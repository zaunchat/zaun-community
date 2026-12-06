//! `bot.get` (§8.13): one bot's card, open to every member.

use zaun_community_protocol::ids::BotId;

use crate::service::bots::card::card_for;
use crate::service::bots::shared::{found, viewer};
use crate::service::{Ctx, Handled, ok};

/// Bot `bot`'s card, as the viewer may see it.
///
/// # Errors
/// `NOT_FOUND`, `NOT_BOUND`, SQLite errors.
pub(crate) fn get(ctx: &mut Ctx<'_>, bot: BotId) -> Handled {
    let (c, owner) = viewer(ctx)?;
    let row = found(ctx, c, bot)?;
    ok(&card_for(&row, ctx.host.bots.as_ref(), owner))
}
