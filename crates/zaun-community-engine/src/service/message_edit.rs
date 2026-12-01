//! `message.edit` and `message.delete` (specification §8.5).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{Delete, Edit, Sequenced};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MessageDeleted, MessageUpdated};
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::permissions::members as checks;

use super::message::{channel_of, embed_pictures, within_json_max};
use super::{Actor, ChannelView, Ctx, Handled, ServiceError, ok};
use crate::repo::attachments;
use crate::repo::messages::{self, MessageRecord};

/// Loads a live message of the envelope's channel; `NOT_FOUND` otherwise.
fn live_message(
    ctx: &Ctx<'_>,
    id: MessageId,
) -> Result<(ChannelView, MessageRecord), ServiceError> {
    let view = ctx.visible_channel(channel_of(ctx)?)?;
    match messages::get(ctx.tx, ctx.community()?, id)? {
        Some(m) if m.channel_id == view.id() && m.content.is_some() => Ok((view, m)),
        _ => Err(ErrorBody::not_found().into()),
    }
}

/// `message.edit`: author only. New embeds need `EMBED_LINKS` and may show only attachments
/// already on the message; the edited message must keep content, an attachment or an embed.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST`, `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub fn edit(ctx: &mut Ctx<'_>, body: &Edit) -> Handled {
    let (view, msg) = live_message(ctx, body.message_id)?;
    let cond = if body.embeds.as_ref().is_some_and(|e| !e.is_empty()) {
        Permissions::SEND_MESSAGES | Permissions::EMBED_LINKS
    } else {
        Permissions::empty()
    };
    ctx.require(Some(&view), false, cond)?;
    if msg.author != ctx.actor()?.id() {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let c = ctx.community()?;
    let files = attachments::of_message(ctx.tx, c, msg.message_id)?;
    // Only new embeds are checked: stored ones passed when they were set.
    if let Some(new) = &body.embeds {
        embed_pictures(new, &files)?;
    }
    let embeds = body.embeds.as_deref().unwrap_or(&msg.embeds);
    if body.content.is_empty() && embeds.is_empty() && files.is_empty() {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    within_json_max(&body.content, embeds)?;
    messages::edit(
        ctx.tx,
        c,
        msg.message_id,
        &body.content,
        body.embeds.as_deref(),
        ctx.now_ms,
    )?;
    let event = Event::MessageUpdated(MessageUpdated {
        message_id: msg.message_id,
        content: body.content.clone(),
        embeds: body.embeds.clone(),
        edited_at: ctx.now_ms,
    });
    let sequence = ctx.emit_channel(view.id(), &event)?;
    ok(&Sequenced { sequence })
}

/// `message.delete`: the author, or `MANAGE_MESSAGES` with H1 (audited).
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub fn delete(ctx: &mut Ctx<'_>, body: &Delete) -> Handled {
    let (view, msg) = live_message(ctx, body.message_id)?;
    let actor = ctx.actor()?.clone();
    let other = msg.author != actor.id();
    ctx.require(Some(&view), other, Permissions::empty())?;
    if other {
        let author = Actor::load(ctx.tx, actor.community, msg.author, ctx.now_ms)?
            .ok_or_else(|| ServiceError::Internal("author missing".into()))?;
        checks::moderate_content(&actor.party(ctx.now_ms), &author.party(ctx.now_ms))
            .map_err(|r| ctx.refuse(&r))?;
    }
    messages::tombstone(ctx.tx, actor.community, msg.message_id, ctx.now_ms)?;
    let sequence = ctx.emit_channel(
        view.id(),
        &Event::MessageDeleted(MessageDeleted {
            message_id: msg.message_id,
        }),
    )?;
    if other {
        let target = ("message", Some(msg.message_id.as_bytes().to_vec()));
        ctx.audit(
            "message.delete",
            target,
            Some(view.id()),
            body.reason.clone(),
            &json!({}),
        )?;
    }
    ok(&Sequenced { sequence })
}
