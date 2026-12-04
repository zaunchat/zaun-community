//! Editing a bot's channel message in answer to an interaction (§8.14).

use zaun_community_protocol::command::object::{MessageBody, check_message_components, flags};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MessageUpdated};
use zaun_community_protocol::ids::MessageId;

use super::super::super::error::body_error;
use super::super::super::mentions::replace_on_edit;
use super::super::super::message::{embed_pictures, within_json_max};
use super::super::super::{Actor, Ctx, ServiceError};
use super::super::post::component_files;
use super::super::reply;
use crate::repo::interactions::InteractionRow;
use crate::repo::{attachments, messages};

/// The flags after an edit: `LOADING` ends; given flags replace the settable ones, and
/// `IS_COMPONENTS_V2` is never removed.
pub(super) fn new_flags(old: u32, given: Option<u32>) -> u32 {
    let kept = old & flags::IS_COMPONENTS_V2;
    match given {
        Some(f) => (f & flags::SETTABLE & !flags::EPHEMERAL) | kept | (old & flags::EPHEMERAL),
        None => old & !flags::LOADING,
    }
}

/// Edits the bot's live message `target` in `row`'s channel with `body` (absent fields stay).
pub(crate) fn edit_channel(
    ctx: &mut Ctx<'_>,
    bot: &Actor,
    row: &InteractionRow,
    target: MessageId,
    body: &MessageBody,
) -> Result<(), ServiceError> {
    let view = reply::channel(ctx, bot, row)?;
    let c = bot.community;
    let msg = messages::get(ctx.tx, c, target)?
        .filter(|m| m.author == bot.id() && m.content.is_some() && m.channel_id == view.id())
        .ok_or_else(ErrorBody::not_found)?;
    let content = body
        .content
        .clone()
        .unwrap_or_else(|| msg.content.clone().unwrap_or_default());
    let embeds = body.embeds.as_deref().unwrap_or(&msg.embeds);
    let components = body.components.as_deref().unwrap_or(&msg.components);
    let wire = new_flags(msg.wire_flags, body.flags);
    let v2 = wire & flags::IS_COMPONENTS_V2 != 0;
    if v2 && (!content.is_empty() || !embeds.is_empty()) {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    check_message_components(components, v2).map_err(|e| ServiceError::from(body_error(&e)))?;
    let files = attachments::of_message(ctx.tx, c, target)?;
    embed_pictures(embeds, &files)?;
    component_files(components, &files)?;
    within_json_max(&content, embeds, components)?;
    messages::edit(
        ctx.tx,
        c,
        target,
        &content,
        body.embeds.as_deref(),
        ctx.now_ms,
    )?;
    messages::set_parts(ctx.tx, c, target, body.components.as_deref(), Some(wire))?;
    let chp = bot.resolver(ctx.now_ms).channel(&view.input());
    let mentions = replace_on_edit(ctx, bot, &chp, target, body.mentions.as_ref())?;
    let event = Event::MessageUpdated(MessageUpdated {
        message_id: target,
        content,
        embeds: body.embeds.clone(),
        components: body.components.clone(),
        flags: (wire != msg.wire_flags).then_some(wire),
        mentions,
        edited_at: ctx.now_ms,
    });
    ctx.emit_channel(view.id(), &event)?;
    Ok(())
}
