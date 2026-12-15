//! `message.edit` (specification §8.5), and the live-message lookup `message.delete` shares.

use zaun_community_protocol::command::message::{Edit, Sequenced};
use zaun_community_protocol::command::object::{
    AutomodSource, assign_ids, check_link_previews, check_message_components, flags,
};
use zaun_community_protocol::event::MessageUpdated;
use zaun_community_protocol::ids::MessageId;

use crate::prelude::*;
use crate::repo::messages::MessageRecord;
use crate::repo::{attachments, interactions, messages};
use crate::review::ReviewKind;
use crate::service::automod::check as automod;
use crate::service::common::error::body_error;
use crate::service::interactions::post::component_files;
use crate::service::messages::mentions::{honoured_mentions, replace_on_edit};
use crate::service::messages::send::{
    channel_of, embed_pictures, embeds_of_sender, within_json_max,
};
use crate::service::review::item::{self, Draft};
use crate::service::review::{flags as review_flags, hold};

/// Loads a live message of the envelope's channel; `NOT_FOUND` otherwise.
pub(crate) fn live_message(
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
/// are for bots only and need `EMBED_LINKS`, and may show only attachments already on the
/// message; removing them (`[]`) needs neither. The edited message must keep content, an
/// attachment or an embed.
///
/// AutoMod checks the new version (§8.17), then a channel some review bot reads holds the
/// edit for review (§8.13 "Review").
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST`, `PAYLOAD_TOO_LARGE`, `BLOCKED`,
/// `INTERNAL`.
pub fn edit(ctx: &mut Ctx<'_>, body: &Edit) -> Handled {
    let (view, msg) = live_message(ctx, body.message_id)?;
    let new_embeds = body.embeds.as_ref().is_some_and(|e| !e.is_empty());
    // Before the permission check, as in `message.send`.
    if let Some(embeds) = &body.embeds {
        embeds_of_sender(ctx, embeds)?;
    }
    let mut cond = Permissions::empty();
    if new_embeds {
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
    // A system message ("pinned a message") is the host's words, not its author's (§8.5).
    if !msg.kind.is_default() {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    if let Some(sealed) = crate::service::e2ee::sealed::check(ctx, &view, body.sealed.as_ref())? {
        return edit_sealed(ctx, &view, &msg, &actor, &chp, body, sealed);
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
    // A link preview kept from before still previews a link of the new content (§8.5).
    if body.embeds.is_none() {
        check_link_previews(&body.content, embeds)
            .map_err(|e| ServiceError::from(body_error(&e)))?;
    }
    let components = new_components.as_deref().unwrap_or(&msg.components);
    let v2 = msg.wire_flags & flags::IS_COMPONENTS_V2 != 0;
    if v2 && (!body.content.is_empty() || !embeds.is_empty()) {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    let stickers = crate::repo::expressions::stickers::of(ctx.tx, c, msg.message_id)?;
    let shows =
        !embeds.is_empty() || !files.is_empty() || !components.is_empty() || !stickers.is_empty();
    if body.content.is_empty() && !shows {
        return Err(ErrorBody::bad_request(Some("content")).into());
    }
    within_json_max(&body.content, embeds, components)?;
    // AutoMod before any review bot (§8.17); a blocked edit leaves the message as it was.
    let checked = automod::Message {
        source: AutomodSource::Edit,
        content: &body.content,
        embeds,
        mentions: body.mentions.as_ref(),
        message_id: msg.message_id,
    };
    if let Some(blocked) = automod::message(ctx, &actor, &view, checked)? {
        return crate::service::automod::refuse(ctx, blocked);
    }
    let draft = || {
        let mentions_after = match &body.mentions {
            Some(m) => honoured_mentions(ctx, &actor, &chp, m.clone())?,
            None => msg.mentions.clone(),
        };
        let d = Draft {
            kind: ReviewKind::Edit,
            message_id: msg.message_id,
            content: &body.content,
            embeds,
            files: &files,
            stickers: &stickers,
            mentions: &mentions_after,
            reply_to: msg.reply_to,
            previous: msg.content.clone(),
        };
        Ok(item::build(&actor, &view, &chp, d))
    };
    // The old version stays as it is until the edit is allowed.
    if let Some(hold) = hold::decide(ctx, &actor, &view, msg.message_id, draft)? {
        ctx.changes.hold = Some(hold);
        return ok(&Empty {});
    }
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
        sealed: None,
    });
    let sequence = ctx.emit_channel(view.id(), &event)?;
    if let Some(before) = msg.content {
        ctx.changes
            .edit_before
            .push((c, view.id(), sequence, before));
    }
    review_flags::file(ctx, &actor, msg.message_id)?;
    ok(&Sequenced { sequence })
}

/// An edit in an encrypted channel (§8.18): the sealed body is replaced; there is no text
/// for AutoMod or review bots, and no earlier text to keep for bots.
fn edit_sealed(
    ctx: &mut Ctx<'_>,
    view: &ChannelView,
    msg: &MessageRecord,
    actor: &Actor,
    chp: &zaun_community_protocol::permissions::Resolved,
    body: &Edit,
    (sealed, epoch): (zaun_community_protocol::command::object::Opaque, u64),
) -> Handled {
    if body.embeds.is_some() || body.components.is_some() {
        return Err(ErrorBody::bad_request(Some("sealed")).into());
    }
    let c = ctx.community()?;
    messages::edit_sealed(ctx.tx, c, msg.message_id, &sealed.0, epoch, ctx.now_ms)?;
    let mentions = replace_on_edit(ctx, actor, chp, msg.message_id, body.mentions.as_ref())?;
    let event = Event::MessageUpdated(MessageUpdated {
        message_id: msg.message_id,
        content: String::new(),
        embeds: None,
        components: None,
        flags: None,
        mentions,
        edited_at: ctx.now_ms,
        sealed: Some(sealed),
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
