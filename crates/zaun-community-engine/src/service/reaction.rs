//! Reactions (specification §8.5, permissions §4.5): `reaction.add`, `reaction.remove`.
//!
//! This file also mounts the §7.1 channel agreement check that `dispatch` runs first.

#[path = "rx_react_msg.rs"]
mod rx_react_msg;
#[path = "rx_scope.rs"]
pub(super) mod rx_scope;

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::message::{ReactionAdd, ReactionRemove};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{Event, ReactionChanged};
use zaun_community_protocol::limits::REACTIONS_PER_MESSAGE;
use zaun_community_protocol::permissions::members as checks;

use crate::service::{Actor, Ctx, Handled, ServiceError, ok};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::ReactionAdd(b) => add(ctx, b),
        Command::ReactionRemove(b) => remove(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// `reaction.add`: `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`, plus `ADD_REACTIONS` when the
/// emoji is not yet on the message; at most 20 distinct emoji per message. The emoji itself
/// was checked by the body validation (§8.5).
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{limit_reached}`, `INTERNAL`.
fn add(ctx: &mut Ctx<'_>, body: &ReactionAdd) -> Handled {
    let (view, msg) = rx_react_msg::target(ctx, body.message_id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    if !rx_react_msg::readable(ctx, &actor, &view, &msg)? {
        return Err(ErrorBody::not_found().into());
    }
    let c = actor.community;
    let state = crate::repo::reactions::state(ctx.tx, c, msg.message_id, actor.id(), &body.emoji)?;
    if !state.present {
        ctx.require(Some(&view), false, Permissions::ADD_REACTIONS)?;
        // SPEC: §8.5/§12 do not name the error for a 21st distinct emoji; it is state, not a
        // body list, so `CONFLICT{limit_reached}` (as for the other per-object caps).
        if state.distinct >= REACTIONS_PER_MESSAGE {
            return Err(ErrorBody::conflict(Reason::LimitReached).into());
        }
    }
    // SPEC: adding a reaction the member already has is not specified; it succeeds and
    // changes nothing (no event).
    if state.mine {
        return ok(&Empty {});
    }
    crate::repo::reactions::insert(
        ctx.tx,
        c,
        msg.message_id,
        actor.id(),
        &body.emoji,
        ctx.now_ms,
    )?;
    let event = Event::ReactionAdded(ReactionChanged {
        message_id: msg.message_id,
        emoji: body.emoji.clone(),
        member_id: actor.id(),
    });
    ctx.emit_channel(view.id(), &event)?;
    ok(&Empty {})
}

/// `reaction.remove`: one's own with `VIEW_CHANNEL`; someone else's with `VIEW_CHANNEL` +
/// `MANAGE_MESSAGES` and H1 (never the owner's, unless by the owner).
///
/// # Errors
/// `NOT_FOUND` (also for a reaction that does not exist), `FORBIDDEN`, `TIMED_OUT`,
/// `INTERNAL`.
fn remove(ctx: &mut Ctx<'_>, body: &ReactionRemove) -> Handled {
    let (view, msg) = rx_react_msg::target(ctx, body.message_id)?;
    let actor = ctx.actor()?.clone();
    let target = body.member_id.unwrap_or(actor.id());
    let other = target != actor.id();
    ctx.require(Some(&view), other, Permissions::empty())?;
    let c = actor.community;
    if other {
        let subject = Actor::load(ctx.tx, c, target, ctx.now_ms)?
            .ok_or_else(|| ServiceError::from(ErrorBody::not_found()))?;
        checks::moderate_content(&actor.party(ctx.now_ms), &subject.party(ctx.now_ms))
            .map_err(|r| ctx.refuse(&r))?;
    }
    // SPEC: removing a reaction that does not exist is not specified; it is `NOT_FOUND`,
    // checked after the permission and hierarchy checks so it reveals nothing more.
    if !crate::repo::reactions::exists(ctx.tx, c, msg.message_id, target, &body.emoji)? {
        return Err(ErrorBody::not_found().into());
    }
    crate::repo::reactions::delete(ctx.tx, c, msg.message_id, target, &body.emoji)?;
    let event = Event::ReactionRemoved(ReactionChanged {
        message_id: msg.message_id,
        emoji: body.emoji.clone(),
        member_id: target,
    });
    ctx.emit_channel(view.id(), &event)?;
    ok(&Empty {})
}
