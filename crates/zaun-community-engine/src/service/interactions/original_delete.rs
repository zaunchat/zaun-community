//! `interaction.original.delete` (specification §8.14).

use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{EphemeralOp, Event, MessageDeleted};
use zaun_community_protocol::ids::InteractionId;

use crate::repo::{interactions, messages};
use crate::service::interactions::reply;
use crate::service::interactions::shared::{invalid_state, own_interaction};
use crate::service::{Ctx, Handled, ok};

/// `interaction.original.delete`.
///
/// # Errors
/// As [`followup`].
pub fn delete(ctx: &mut Ctx<'_>, id: InteractionId) -> Handled {
    let (bot, mut row) = own_interaction(ctx, id)?;
    let original = row.original_id.take().ok_or_else(invalid_state)?;
    if row.ephemeral {
        reply::ephemeral(ctx, &row, EphemeralOp::Deleted, None)?;
        row.ephemeral_message = None;
    } else {
        let view = reply::channel(ctx, &bot, &row)?;
        let msg = messages::get(ctx.tx, bot.community, original)?
            .filter(|m| m.author == bot.id() && m.content.is_some())
            .ok_or_else(ErrorBody::not_found)?;
        messages::tombstone(ctx.tx, bot.community, msg.message_id, ctx.now_ms)?;
        ctx.emit_channel(
            view.id(),
            &Event::MessageDeleted(MessageDeleted {
                message_id: msg.message_id,
            }),
        )?;
    }
    interactions::save(ctx.tx, bot.community, &row)?;
    ok(&serde_json::json!({}))
}
