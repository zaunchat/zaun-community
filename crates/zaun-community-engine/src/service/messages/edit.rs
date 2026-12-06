//! `message.edit` and `message.delete` (specification §8.5).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{Delete, Edit, Sequenced};
use zaun_community_protocol::command::object::{assign_ids, check_message_components, flags};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MessageDeleted, MessageUpdated};
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::permissions::members as checks;

use crate::repo::messages::{self, MessageRecord};
use crate::repo::{attachments, interactions};
use crate::service::common::error::body_error;
use crate::service::interactions::post::component_files;
use crate::service::messages::mentions::replace_on_edit;
use crate::service::messages::send::{channel_of, embed_pictures, within_json_max};
use crate::service::{Actor, ChannelView, Ctx, Handled, ServiceError, ok};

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

/// `message.edit`: author only. New mentions replace the old ones, honoured as `message.send`
/// honours them; naming anyone needs `SEND_MESSAGES` (clearing them does not). New embeds
/// need `EMBED_LINKS` and may show only attachments already on the message; the edited
/// message must keep content, an attachment or an embed.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST`, `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub fn edit(ctx: &mut Ctx<'_>, body: &Edit) -> Handled {
    let (view, msg) = live_message(ctx, body.message_id)?;
    let mut cond = Permissions::empty();
    if body.embeds.as_ref().is_some_and(|e| !e.is_empty()) {
        cond |= Permissions::SEND_MESSAGES | Permissions::EMBED_LINKS;
    }
    // An edit's mentions notify like a new message's.
    if body
        .mentions
        .as_ref()
        .is_some_and(|m| m.everyone || !m.members.is_empty() || !m.roles.is_empty())
    {
        cond |= Permissions::SEND_MESSAGES;
    }
    let chp = ctx.require(Some(&view), false, cond)?;
    let actor = ctx.actor()?.clone();
    if msg.author != actor.id() {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let c = ctx.community()?;
    let files = attachments::of_message(ctx.tx, c, msg.message_id)?;
    // Only new embeds are checked: stored ones passed when they were set.
    if let Some(new) = &body.embeds {
        embed_pictures(new, &files)?;
    }
    let new_components = body.components.clone().map(|mut c| {
        assign_ids(&mut c);
        c
    });
    if let Some(new) = &new_components {
        components_of_bot(ctx, &msg, new)?;
        component_files(new, &files)?;
    }
    let embeds = body.embeds.as_deref().unwrap_or(&msg.embeds);
    let components = new_components.as_deref().unwrap_or(&msg.components);
    let v2 = msg.wire_flags & flags::IS_COMPONENTS_V2 != 0;
    if v2 && (!body.content.is_empty() || !embeds.is_empty()) {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    let shows = !embeds.is_empty() || !files.is_empty() || !components.is_empty();
    if body.content.is_empty() && !shows {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    within_json_max(&body.content, embeds, components)?;
    messages::edit(
        ctx.tx,
        c,
        msg.message_id,
        &body.content,
        body.embeds.as_deref(),
        ctx.now_ms,
    )?;
    messages::set_parts(ctx.tx, c, msg.message_id, new_components.as_deref(), None)?;
    let mentions = replace_on_edit(ctx, &actor, &chp, msg.message_id, body.mentions.as_ref())?;
    let event = Event::MessageUpdated(MessageUpdated {
        message_id: msg.message_id,
        content: body.content.clone(),
        embeds: body.embeds.clone(),
        components: new_components,
        flags: None,
        mentions,
        edited_at: ctx.now_ms,
    });
    let sequence = ctx.emit_channel(view.id(), &event)?;
    ok(&Sequenced { sequence })
}

/// New components of an edit: the author is a bot, and they fit the message's layout (V1 or
/// V2, from its stored flags).
fn components_of_bot(
    ctx: &Ctx<'_>,
    msg: &MessageRecord,
    new: &[zaun_community_protocol::command::object::Component],
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    if !new.is_empty() && interactions::bot_of_member(ctx.tx, c, msg.author)?.is_none() {
        return Err(ErrorBody::bad_request(Some("components")).into());
    }
    let v2 = msg.wire_flags & flags::IS_COMPONENTS_V2 != 0;
    check_message_components(new, v2).map_err(|e| body_error(&e).into())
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
