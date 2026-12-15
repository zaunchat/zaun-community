//! `message.send`, `message.edit`, `message.delete` (specification §8.5, §8.7).

use zaun_community_protocol::command::message::{Send, Sent};
use zaun_community_protocol::command::object::{
    AutomodSource, Component, Embed, MessageKind, check_pictures, flags, message_json_len_with,
    person_may_send,
};
use zaun_community_protocol::ids::{AttachmentId, MessageId};
use zaun_community_protocol::limits::MESSAGE_JSON_MAX;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::Resolved;

use crate::prelude::*;
use crate::repo::attachments::{AttachmentRecord, State as AttachmentState};
use crate::repo::{attachments, delivery, messages};
use crate::review::ReviewKind;
use crate::service::automod::check as automod;
use crate::service::common::error::body_error;
use crate::service::interactions::post::{Post, component_files, post};
use crate::service::interactions::shared::bots_only;
use crate::service::messages::history::within_history;
use crate::service::messages::mentions::honoured_mentions;
use crate::service::review::item::{self, Draft};
use crate::service::review::{flags as review_flags, hold};

/// The channel of a channel-scoped command: the envelope's `channel_id` (§7.1).
///
/// # Errors
/// `BAD_REQUEST{field: "channel_id"}` when absent.
pub fn channel_of(ctx: &Ctx<'_>) -> Result<ChannelId, ServiceError> {
    ctx.envelope
        .channel_id
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")).into())
}

/// Whether text contains a link, for `EMBED_LINKS` (§8.5).
// SPEC: §8.5 does not define "contains a URL"; a scheme separator or a `www.` prefix counts.
pub(crate) fn has_link(text: &str) -> bool {
    text.contains("://") || text.to_ascii_lowercase().contains("www.")
}

/// `message.send`. Once every check passed, AutoMod checks it (§8.17: `BLOCKED` when a rule
/// blocks it), then a channel some review bot reads is held for review instead of posted
/// (§8.13 "Review": answered later, or `BLOCKED`).
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `SLOWMODE_ACTIVE`, `UNSUPPORTED_FEATURE`,
/// `BAD_REQUEST`, `BLOCKED`, `INTERNAL`.
pub fn send(ctx: &mut Ctx<'_>, body: &Send) -> Handled {
    let ch = channel_of(ctx)?;
    let view = ctx.visible_channel(ch)?;
    if view.rec.kind == ChannelKind::Category {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    // A person sends at most one link preview; other embeds are for bots, as components are
    // (§8.5): refused before the permission check, so a person is never told it lacks
    // `EMBED_LINKS` for an embed it may not send at all.
    embeds_of_sender(ctx, &body.embeds)?;
    let mut cond = if has_link(&body.content) {
        Permissions::EMBED_LINKS
    } else {
        Permissions::empty()
    };
    if !body.attachments.is_empty() {
        cond |= Permissions::ATTACH_FILES;
    }
    if !body.embeds.is_empty() {
        cond |= Permissions::EMBED_LINKS;
    }
    let chp = ctx.require(Some(&view), false, cond)?;
    // Encrypted channels (§8.18): a sealed body of the current epoch, from a group member.
    let sealed = crate::service::e2ee::sealed::check(ctx, &view, body.sealed.as_ref())?;
    crate::service::dms::rules::before_send(ctx, &view)?;
    let actor = ctx.actor()?.clone();
    let wire_flags = body.flags.unwrap_or(0);
    // Components and the V2 layout are for bots only (§8.14).
    let v2 = wire_flags & flags::IS_COMPONENTS_V2 != 0;
    bots_only(ctx, !body.components.is_empty() || v2, "components")?;
    within_json_max(&body.content, &body.embeds, &body.components)?;
    let files = own_uploads(ctx, &actor, ch, &body.attachments)?;
    embed_pictures(&body.embeds, &files)?;
    component_files(&body.components, &files)?;
    crate::service::expressions::stickers::check(ctx, &body.sticker_ids)?;
    check_slowmode(ctx, &actor, &view, &chp)?;
    if let Some(r) = body.reply_to {
        // Only a message the sender could read here: a reply never confirms that a message
        // hidden by its floor or a history policy exists (§10.6, §11).
        // SPEC: §8.5 names no check on `reply_to`; a lockdown's `restrict_expensive` window
        // is not applied, as a reply reads nothing.
        let found = messages::get(ctx.tx, actor.community, r)?.filter(|m| m.channel_id == ch);
        let readable = match &found {
            Some(m) => within_history(ctx, &actor, &view, m)?,
            None => false,
        };
        if !readable {
            return Err(ErrorBody::not_found().into());
        }
    }
    let mentions = honoured_mentions(ctx, &actor, &chp, body.mentions.clone().unwrap_or_default())?;
    let id = match &ctx.review {
        Some(pass) => pass.message_id,
        None => ctx.new_id(MessageId::random)?,
    };
    // AutoMod before any review bot (§8.17): a block is answered now, its alerts kept. A
    // sealed message has no text the host could check or show a reviewer (§8.18).
    let checked = automod::Message {
        source: AutomodSource::Message,
        content: &body.content,
        embeds: &body.embeds,
        mentions: body.mentions.as_ref(),
        message_id: id,
    };
    if sealed.is_none()
        && let Some(blocked) = automod::message(ctx, &actor, &view, checked)?
    {
        return crate::service::automod::refuse(ctx, blocked);
    }
    let draft = || {
        let d = Draft {
            kind: ReviewKind::Post,
            message_id: id,
            content: &body.content,
            embeds: &body.embeds,
            files: &files,
            stickers: &body.sticker_ids,
            mentions: &mentions,
            reply_to: body.reply_to,
            previous: None,
        };
        Ok(item::build(&actor, &view, &chp, d))
    };
    if sealed.is_none()
        && let Some(hold) = hold::decide(ctx, &actor, &view, id, draft)?
    {
        ctx.changes.hold = Some(hold);
        return ok(&Empty {});
    }
    let (message_id, sequence) = post(
        ctx,
        &actor,
        &view,
        Post {
            id: Some(id),
            content: body.content.clone(),
            embeds: body.embeds.clone(),
            components: body.components.clone(),
            wire_flags,
            metadata: None,
            reply_to: body.reply_to,
            mentions,
            files,
            stickers: body.sticker_ids.clone(),
            kind: MessageKind::Default,
            reference: None,
            sealed,
        },
    )?;
    delivery::slowmode_touch(ctx.tx, actor.community, ch, actor.id(), ctx.now_ms)?;
    review_flags::file(ctx, &actor, message_id)?;
    ok(&Sent {
        message_id,
        sequence,
        timestamp: ctx.now_ms,
    })
}

/// What a sender may put in `embeds` (§8.5): a bot anything the body rules allow, a person
/// nothing or one link preview (`type: "link"`).
///
/// # Errors
/// `BAD_REQUEST{field: "embeds"}`.
pub(crate) fn embeds_of_sender(ctx: &Ctx<'_>, embeds: &[Embed]) -> Result<(), ServiceError> {
    bots_only(ctx, !person_may_send(embeds), "embeds")
}

/// The attachments `message.send` lists: each the sender's own upload to this channel,
/// stored and on no message yet.
///
/// # Errors
/// `NOT_FOUND` for an id that is not the sender's upload to this channel;
/// `CONFLICT{invalid_state}` for one still arriving or already on a message;
/// `UNSUPPORTED_FEATURE` when the host has no attachments.
pub(crate) fn own_uploads(
    ctx: &Ctx<'_>,
    actor: &Actor,
    ch: ChannelId,
    ids: &[AttachmentId],
) -> Result<Vec<AttachmentRecord>, ServiceError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ctx.host.attachments.is_none() {
        return Err(ErrorBody::unsupported_feature("attachments").into());
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let rec = attachments::get(ctx.tx, actor.community, *id)?
            .filter(|r| r.uploader == actor.id() && r.channel == ch)
            .ok_or_else(ErrorBody::not_found)?;
        let ready = matches!(rec.state, AttachmentState::Stored | AttachmentState::Relay);
        if !ready || rec.message.is_some() {
            return Err(ErrorBody::conflict(Reason::InvalidState).into());
        }
        out.push(rec);
    }
    Ok(out)
}

/// A message's content, embeds and components together within [`MESSAGE_JSON_MAX`] bytes of
/// JSON, so every stored message fits a `message.history` page (§12).
///
/// # Errors
/// `PAYLOAD_TOO_LARGE{limit}`.
pub(crate) fn within_json_max(
    content: &str,
    embeds: &[Embed],
    components: &[Component],
) -> Result<(), ServiceError> {
    if message_json_len_with(content, embeds, components) > MESSAGE_JSON_MAX {
        let limit = u64::try_from(MESSAGE_JSON_MAX).unwrap_or(u64::MAX);
        return Err(ErrorBody::payload_too_large(limit).into());
    }
    Ok(())
}

/// Every picture an embed shows is one of the message's attachments `files` (§8.5), and an
/// image a client can show without loading anything else: `image/*`, but not SVG, which can
/// refer to remote resources.
///
/// # Errors
/// `BAD_REQUEST` naming the embed field at fault.
pub(crate) fn embed_pictures(
    embeds: &[Embed],
    files: &[AttachmentRecord],
) -> Result<(), ServiceError> {
    let ids: Vec<AttachmentId> = files.iter().map(|f| f.id).collect();
    check_pictures(embeds, &ids).map_err(|e| body_error(&e))?;
    for embed in embeds {
        for (field, id) in embed.attachments() {
            let mime = files
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.mime.to_ascii_lowercase())
                .unwrap_or_default();
            if !mime.starts_with("image/") || mime.starts_with("image/svg") {
                return Err(ErrorBody::bad_request(Some(field)).into());
            }
        }
    }
    Ok(())
}

/// §8.7: `max(slowmode_s, forced)`; `BYPASS_SLOWMODE` skips the channel's part only; the
/// owner skips both.
fn check_slowmode(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    chp: &Resolved,
) -> Result<(), ServiceError> {
    if actor.is_owner {
        return Ok(());
    }
    let own = if chp.has(Permissions::BYPASS_SLOWMODE) {
        0
    } else {
        view.rec.slowmode_s
    };
    let secs = u64::from(own.max(actor.forced_slowmode_s));
    if secs == 0 {
        return Ok(());
    }
    if let Some(last) = delivery::slowmode_last(ctx.tx, actor.community, view.id(), actor.id())? {
        let until = last.saturating_add(secs * 1000);
        if ctx.now_ms < until {
            return Err(ErrorBody::slowmode_active(until - ctx.now_ms).into());
        }
    }
    Ok(())
}
