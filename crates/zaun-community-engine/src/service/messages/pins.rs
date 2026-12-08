//! `message.pin`, `message.unpin` and `channel.pins` (specification §8.5).
//!
//! A pin needs `VIEW_CHANNEL` + `PIN_MESSAGES` in the message's channel and a message the
//! member may read under the `message.history` rules; at most 250 per channel. Pinning posts
//! a system message (`kind: "pin"`) by the pinner that names the pinned message; unpinning
//! posts none. Both are audited and announced with `channel.pins_updated` on the channel
//! stream. A pin goes with its message (the schema removes it with the row or its tombstone).

use serde_json::json;
use zaun_community_protocol::command::message::{Pin, PinnedMessage, Pins, PinsPage, Unpin};
use zaun_community_protocol::command::object::{Mentions, MessageKind, flags};
use zaun_community_protocol::event::PinsUpdated;
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::limits::{PAGE_BYTES, PINS_PER_CHANNEL};

use crate::prelude::*;
use crate::repo::messages;
use crate::repo::messages::MessageRecord;
use crate::repo::pins::{self, PinRecord};
use crate::service::common::budget::{Budget, json_len};
use crate::service::common::views;
use crate::service::interactions::post::{Post, post};
use crate::service::messages::edit::live_message;
use crate::service::messages::history::{readable, within_history};

/// The live message `id` of the envelope's channel that the actor may pin or unpin: the
/// command's bits, then a message it may read under the history rules (as a reply, without
/// a lockdown's `restrict_expensive` window: nothing is read).
fn pin_target(ctx: &Ctx<'_>, id: MessageId) -> Result<(ChannelView, MessageRecord), ServiceError> {
    let (view, msg) = live_message(ctx, id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?;
    // An ephemeral message is never stored; the flag check only keeps that true here.
    if msg.wire_flags & flags::EPHEMERAL != 0 || !within_history(ctx, actor, &view, &msg)? {
        return Err(ErrorBody::not_found().into());
    }
    Ok((view, msg))
}

/// `message.pin`: idempotent; a system message cannot be pinned (`CONFLICT{invalid_state}`),
/// nor a 251st message of the channel (`CONFLICT{limit_reached}`).
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `CONFLICT`, `INTERNAL`.
pub(crate) fn pin(ctx: &mut Ctx<'_>, body: &Pin) -> Handled {
    let (view, msg) = pin_target(ctx, body.message_id)?;
    if !msg.kind.is_default() {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    // Pinning a pinned message changes nothing: no event, notice or audit entry.
    if pins::get(ctx.tx, c, msg.message_id)?.is_some() {
        return ok(&Empty {});
    }
    let (count, newest) = pins::tally(ctx.tx, c, view.id())?;
    if count >= PINS_PER_CHANNEL {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    // Distinct within the channel, so `pinned_at` is the `channel.pins` cursor.
    let pinned_at = newest.map_or(ctx.now_ms, |t| ctx.now_ms.max(t.saturating_add(1)));
    let pin = PinRecord {
        message_id: msg.message_id,
        channel_id: view.id(),
        pinned_at,
        pinned_by: actor.id(),
    };
    pins::insert(ctx.tx, c, &pin)?;
    ctx.emit_channel(
        view.id(),
        &Event::PinsUpdated(PinsUpdated {
            message_id: msg.message_id,
            pinned: true,
            pinned_at: Some(pinned_at),
            pinned_by: Some(actor.id()),
        }),
    )?;
    // "Pinned a message", by the pinner (Discord's CHANNEL_PINNED_MESSAGE).
    post(
        ctx,
        &actor,
        &view,
        Post {
            id: None,
            content: String::new(),
            embeds: Vec::new(),
            components: Vec::new(),
            wire_flags: 0,
            metadata: None,
            reply_to: None,
            mentions: Mentions::default(),
            files: Vec::new(),
            stickers: Vec::new(),
            kind: MessageKind::Pin,
            reference: Some(msg.message_id),
        },
    )?;
    audit(ctx, "message.pin", &view, msg.message_id)?;
    ok(&Empty {})
}

/// `message.unpin`: idempotent; no system message.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub(crate) fn unpin(ctx: &mut Ctx<'_>, body: &Unpin) -> Handled {
    let (view, msg) = pin_target(ctx, body.message_id)?;
    let c = ctx.community()?;
    if !pins::delete(ctx.tx, c, msg.message_id)? {
        return ok(&Empty {});
    }
    ctx.emit_channel(
        view.id(),
        &Event::PinsUpdated(PinsUpdated {
            message_id: msg.message_id,
            pinned: false,
            pinned_at: None,
            pinned_by: None,
        }),
    )?;
    audit(ctx, "message.unpin", &view, msg.message_id)?;
    ok(&Empty {})
}

fn audit(
    ctx: &mut Ctx<'_>,
    action: &'static str,
    view: &ChannelView,
    m: MessageId,
) -> Result<(), ServiceError> {
    let target = ("message", Some(m.as_bytes().to_vec()));
    ctx.audit(action, target, Some(view.id()), None, &json!({}))?;
    Ok(())
}

/// `channel.pins`: the pins before `before`, newest pin first, of messages the member may
/// read as `message.history` would show them (floor, policies, a lockdown's
/// `restrict_expensive` window; a bot without `message_content` gets them stripped). A page
/// stops at `limit` or before its JSON exceeds `PAGE_BYTES`; `has_more` says whether a
/// readable pin follows.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `FORBIDDEN`, `INTERNAL`.
pub(crate) fn list(ctx: &mut Ctx<'_>, body: &Pins) -> Handled {
    let ch = body
        .channel_id
        .or(ctx.envelope.channel_id)
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
    let view = ctx.visible_channel(ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let limit = body.limit_or_default() as usize;
    let strip = actor.member.bot_id.is_some()
        && view.dm.is_none()
        && crate::distrib::strip::needs_stripping(ctx.tx, c, actor.id())?;
    // At most `PINS_PER_CHANNEL` rows: read them all and skip the unreadable ones.
    let all = pins::page(ctx.tx, c, ch, body.before, PINS_PER_CHANNEL as u32 + 1)?;
    let mut out = Vec::with_capacity(limit.min(all.len()));
    let mut budget = Budget::new(PAGE_BYTES);
    let mut has_more = false;
    for pin in &all {
        let Some(m) = messages::get(ctx.tx, c, pin.message_id)? else {
            continue;
        };
        if !readable(ctx, &actor, &view, &m)? {
            continue;
        }
        if out.len() >= limit {
            has_more = true;
            break;
        }
        let mut message = views::message(ctx.tx, c, &m, actor.id())?;
        if strip {
            let replied = match message.reply_to {
                Some(r) => crate::distrib::strip::message_author(ctx.tx, c, r)?,
                None => None,
            };
            crate::distrib::strip::strip_message(&mut message, actor.id(), replied);
        }
        let item = PinnedMessage {
            pinned_at: pin.pinned_at,
            pinned_by: pin.pinned_by,
            message,
        };
        if !budget.take(json_len(&item)) {
            has_more = true;
            break;
        }
        out.push(item);
    }
    ok(&PinsPage {
        pins: out,
        has_more,
    })
}
