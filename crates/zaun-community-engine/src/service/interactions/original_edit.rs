//! Editing a bot's channel message in answer to an interaction (§8.14).

use zaun_community_protocol::command::object::{
    Component, Embed, MessageBody, assign_ids, check_message_components, flags,
};
use zaun_community_protocol::event::MessageUpdated;
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::permissions::Resolved;

use crate::prelude::*;
use crate::repo::attachments::AttachmentRecord;
use crate::repo::interactions::InteractionRow;
use crate::repo::{attachments, messages};
use crate::service::common::error::body_error;
use crate::service::interactions::post::component_files;
use crate::service::interactions::reply;
use crate::service::messages::mentions::replace_on_edit;
use crate::service::messages::send::{embed_pictures, has_link, within_json_max};

/// The flags after an edit: `LOADING` ends; given flags replace the settable ones, and
/// `IS_COMPONENTS_V2` is never removed.
///
/// # Errors
/// `BAD_REQUEST{field:"flags"}` when given flags would add or remove `EPHEMERAL`: a private
/// reply never becomes a channel message, nor the reverse.
// SPEC: §8.14 does not say what an edit's EPHEMERAL bit means; dropping it silently posted a
// slow bot's private answer publicly (audit A2), so a change is refused.
pub(crate) fn new_flags(old: u32, given: Option<u32>) -> Result<u32, ServiceError> {
    let kept = old & flags::IS_COMPONENTS_V2;
    match given {
        Some(f) if (f ^ old) & flags::EPHEMERAL != 0 => {
            Err(ErrorBody::bad_request(Some("flags")).into())
        }
        Some(f) => Ok((f & flags::SETTABLE) | kept),
        None => Ok(old & !flags::LOADING),
    }
}

/// The layout of an edited message: with `IS_COMPONENTS_V2` no content or embeds, components
/// valid for the layout, pictures and files among `files` (the message's attachments), and
/// the whole within the JSON size.
///
/// # Errors
/// `BAD_REQUEST` naming the field, `PAYLOAD_TOO_LARGE`.
pub(crate) fn check_layout(
    content: &str,
    embeds: &[Embed],
    components: &[Component],
    wire: u32,
    files: &[AttachmentRecord],
) -> Result<(), ServiceError> {
    let v2 = wire & flags::IS_COMPONENTS_V2 != 0;
    if v2 && (!content.is_empty() || !embeds.is_empty()) {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    check_message_components(components, v2).map_err(|e| ServiceError::from(body_error(&e)))?;
    embed_pictures(embeds, files)?;
    component_files(components, files)?;
    within_json_max(content, embeds, components)
}

/// What an edit of a bot's reply needs of the bot in the channel `view`: new embeds or a link
/// in new content need `EMBED_LINKS` (as `message.edit`); returns the bot's permissions there.
///
/// # Errors
/// `FORBIDDEN`.
pub(crate) fn check_edit(
    ctx: &Ctx<'_>,
    bot: &Actor,
    view: &ChannelView,
    body: &MessageBody,
) -> Result<Resolved, ServiceError> {
    let mut needed = Permissions::VIEW_CHANNEL;
    let embeds = body.embeds.as_ref().is_some_and(|e| !e.is_empty());
    if embeds || body.content.as_deref().is_some_and(has_link) {
        needed |= Permissions::EMBED_LINKS;
    }
    let chp = bot.resolver(ctx.now_ms).channel(&view.input());
    chp.require(needed).map_err(|d| ctx.deny(&d))?;
    Ok(chp)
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
    let new_components = body.components.clone().map(|mut c| {
        assign_ids(&mut c);
        c
    });
    let components = new_components.as_deref().unwrap_or(&msg.components);
    let wire = new_flags(msg.wire_flags, body.flags)?;
    let files = attachments::of_message(ctx.tx, c, target)?;
    let chp = check_edit(ctx, bot, &view, body)?;
    check_layout(&content, embeds, components, wire, &files)?;
    messages::edit(
        ctx.tx,
        c,
        target,
        &content,
        body.embeds.as_deref(),
        ctx.now_ms,
    )?;
    messages::set_parts(ctx.tx, c, target, new_components.as_deref(), Some(wire))?;
    let mentions = replace_on_edit(ctx, bot, &chp, target, body.mentions.as_ref())?;
    let event = Event::MessageUpdated(MessageUpdated {
        message_id: target,
        content,
        embeds: body.embeds.clone(),
        components: new_components,
        flags: (wire != msg.wire_flags).then_some(wire),
        mentions,
        edited_at: ctx.now_ms,
        sealed: None,
    });
    let sequence = ctx.emit_channel(view.id(), &event)?;
    if let Some(before) = msg.content.clone() {
        ctx.changes
            .edit_before
            .push((c, view.id(), sequence, before));
    }
    Ok(())
}
