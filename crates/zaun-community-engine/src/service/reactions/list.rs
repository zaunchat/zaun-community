//! `reaction.list` and `reaction.clear` (specification §8.5).

use serde_json::json;
use zaun_community_protocol::command::message::{ReactionClear, ReactionList, ReactionMembers};
use zaun_community_protocol::event::ReactionChanged;

use crate::prelude::*;
use crate::service::reactions::target;

/// `reaction.list`: the members who reacted with one emoji (a custom one matched by id, as
/// `reaction.remove` matches it), in member-id order after `after`; `next` when more follow.
/// `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY` and a message readable under the history rules,
/// else `NOT_FOUND`. A page of 100 member ids is far below `PAGE_BYTES`.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `FORBIDDEN`, `INTERNAL`.
pub(crate) fn list(ctx: &mut Ctx<'_>, body: &ReactionList) -> Handled {
    let (view, msg) = target::target(ctx, body.message_id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    if !target::readable(ctx, &actor, &view, &msg)? {
        return Err(ErrorBody::not_found().into());
    }
    let emoji =
        crate::service::expressions::react::canonical(ctx, msg.message_id, &body.emoji, false)?;
    let limit = body.limit_or_default();
    let mut ids = crate::repo::reactions::members(
        ctx.tx,
        actor.community,
        msg.message_id,
        &emoji,
        body.after,
        limit.saturating_add(1),
    )?;
    let more = ids.len() > limit as usize;
    ids.truncate(limit as usize);
    let next = if more { ids.last().copied() } else { None };
    ok(&ReactionMembers {
        member_ids: ids,
        next,
    })
}

/// `reaction.clear`: removes every reaction on a message, or every one with `emoji`, and
/// announces each removed `(member, emoji)` as its own `reaction.removed` (no new event kind,
/// so every client already applies it). `VIEW_CHANNEL` + `MANAGE_MESSAGES`, and a message
/// the moderator may read as `message.history` (`READ_MESSAGE_HISTORY` and the history rules),
/// else `NOT_FOUND`. Clearing nothing changes nothing (no
/// event, no audit entry); otherwise audited as `reaction.clear` against the message.
///
/// # Errors
/// `BAD_REQUEST`, `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub(crate) fn clear(ctx: &mut Ctx<'_>, body: &ReactionClear) -> Handled {
    let (view, msg) = target::target(ctx, body.message_id)?;
    let held = ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    // Readable as `message.history` reads it, `READ_MESSAGE_HISTORY` included: clearing never
    // confirms a message the moderator cannot read.
    if !held.has(Permissions::READ_MESSAGE_HISTORY) || !target::readable(ctx, &actor, &view, &msg)?
    {
        return Err(ErrorBody::not_found().into());
    }
    let emoji = match &body.emoji {
        Some(e) => Some(crate::service::expressions::react::canonical(
            ctx,
            msg.message_id,
            e,
            false,
        )?),
        None => None,
    };
    let removed =
        crate::repo::reactions::clear(ctx.tx, actor.community, msg.message_id, emoji.as_deref())?;
    if removed.is_empty() {
        return ok(&Empty {});
    }
    let count = removed.len();
    for (member_id, emoji) in removed {
        let event = Event::ReactionRemoved(ReactionChanged {
            message_id: msg.message_id,
            emoji,
            member_id,
        });
        ctx.emit_channel(view.id(), &event)?;
    }
    let mut changes = json!({ "reactions": [count, 0] });
    if let Some(e) = emoji {
        changes["emoji"] = json!([e, null]);
    }
    let target = ("message", Some(msg.message_id.as_bytes().to_vec()));
    ctx.audit("reaction.clear", target, Some(view.id()), None, &changes)?;
    ok(&Empty {})
}
