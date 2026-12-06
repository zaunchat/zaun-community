//! Follow-ups and the original response after it was sent: `interaction.followup`,
//! `interaction.original.edit`, `interaction.original.delete`, and `UPDATE_MESSAGE` (§8.14).

pub(crate) use crate::service::interactions::original_edit::edit_channel;

use zaun_community_protocol::command::interaction::{Followup, OriginalEdit, Replied};
use zaun_community_protocol::command::object::{Message, MessageBody, assign_ids};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{EphemeralOp, Event, MessageDeleted};
use zaun_community_protocol::ids::{InteractionId, MessageId};
use zaun_community_protocol::limits::INTERACTION_FOLLOWUPS;

use crate::repo::{interactions, messages};
use crate::service::interactions::{invalid_state, own_interaction, reply};
use crate::service::messages::mentions::honoured_mentions;
use crate::service::{Actor, Ctx, Handled, ServiceError, ok};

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

/// `interaction.original.edit`: absent fields stay; a deferred reply stops loading.
///
/// # Errors
/// As [`followup`].
pub fn edit(ctx: &mut Ctx<'_>, body: &OriginalEdit) -> Handled {
    let (bot, mut row) = own_interaction(ctx, body.interaction_id)?;
    let original = row.original_id.ok_or_else(invalid_state)?;
    if row.ephemeral {
        edit_ephemeral(ctx, &bot, &mut row, &body.body)?;
    } else {
        edit_message(ctx, &bot, &row, original, &body.body)?;
    }
    if row.state == "deferred" {
        row.state = "answered".to_owned();
    }
    interactions::save(ctx.tx, bot.community, &row)?;
    ok(&serde_json::json!({}))
}

/// Edits `row`'s ephemeral original response (absent fields stay); the invoker sees the
/// update under `row`'s interaction id. The edit is checked as a channel edit is (layout,
/// components, pictures, `EMBED_LINKS`, mentions); an ephemeral message has no attachments.
fn edit_ephemeral(
    ctx: &mut Ctx<'_>,
    bot: &Actor,
    row: &mut interactions::InteractionRow,
    b: &MessageBody,
) -> Result<(), ServiceError> {
    let text = row.ephemeral_message.clone().ok_or_else(invalid_state)?;
    let mut m: Message =
        serde_json::from_str(&text).map_err(|e| ServiceError::Internal(e.to_string()))?;
    let view = reply::channel(ctx, bot, row)?;
    let chp = crate::service::interactions::original_edit::check_edit(ctx, bot, &view, b)?;
    if let Some(c) = &b.content {
        m.content.clone_from(c);
    }
    if let Some(e) = &b.embeds {
        m.embeds.clone_from(e);
    }
    if let Some(x) = &b.mentions {
        m.mentions = honoured_mentions(ctx, bot, &chp, x.clone())?;
    }
    if let Some(c) = &b.components {
        m.components.clone_from(c);
        assign_ids(&mut m.components);
    }
    m.flags = crate::service::interactions::original_edit::new_flags(m.flags, b.flags)?;
    crate::service::interactions::original_edit::check_layout(
        &m.content,
        &m.embeds,
        &m.components,
        m.flags,
        &[],
    )?;
    m.edited_at = Some(ctx.now_ms);
    row.ephemeral_message = reply::ephemeral(ctx, row, EphemeralOp::Updated, Some(m))?;
    Ok(())
}

/// Edits message `target` of a component interaction `row`: the bot's channel message, or
/// the ephemeral reply (to the same invoker) that held the component.
pub(crate) fn edit_message(
    ctx: &mut Ctx<'_>,
    bot: &Actor,
    row: &interactions::InteractionRow,
    target: MessageId,
    body: &MessageBody,
) -> Result<(), ServiceError> {
    let source = interactions::ephemeral_source(
        ctx.tx,
        bot.community,
        row.channel_id,
        row.invoker,
        target,
        ctx.now_ms,
    )?;
    match source {
        Some(mut src) if src.bot_id == row.bot_id => {
            edit_ephemeral(ctx, bot, &mut src, body)?;
            interactions::save(ctx.tx, bot.community, &src).map_err(ServiceError::from)
        }
        _ => edit_channel(ctx, bot, row, target, body),
    }
}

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
