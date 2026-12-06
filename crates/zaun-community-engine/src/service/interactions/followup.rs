//! `interaction.followup` (specification §8.14).

use zaun_community_protocol::command::interaction::{Followup, Replied};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::INTERACTION_FOLLOWUPS;

use crate::repo::interactions;
use crate::service::interactions::reply;
use crate::service::interactions::shared::{invalid_state, own_interaction};
use crate::service::{Ctx, Handled, ok};

/// `interaction.followup`: after a response, at most 10.
///
/// # Errors
/// `NOT_FOUND`, `CONFLICT{invalid_state}` (no response yet, or failed), `CONFLICT{limit_reached}`,
/// `BAD_REQUEST`, `FORBIDDEN`, `INTERNAL`.
pub fn followup(ctx: &mut Ctx<'_>, body: &Followup) -> Handled {
    let (bot, mut row) = own_interaction(ctx, body.interaction_id)?;
    if !matches!(row.state.as_str(), "answered" | "deferred") {
        return Err(invalid_state());
    }
    if row.followups as usize >= INTERACTION_FOLLOWUPS {
        return Err(
            ErrorBody::conflict(zaun_community_protocol::envelope::Reason::LimitReached).into(),
        );
    }
    let sent = reply::send(ctx, &bot, &row, &body.body, 0)?;
    row.followups += 1;
    interactions::save(ctx.tx, bot.community, &row)?;
    ok(&Replied {
        message_id: sent.ephemeral.is_none().then_some(sent.id),
    })
}
