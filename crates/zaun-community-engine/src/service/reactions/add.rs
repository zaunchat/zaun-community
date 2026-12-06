//! `reaction.add` (specification §8.5, permissions §4.5).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::ReactionAdd;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{Event, ReactionChanged};
use zaun_community_protocol::limits::REACTIONS_PER_MESSAGE;

use crate::service::reactions::target;
use crate::service::{Ctx, Handled, ok};

/// `reaction.add`: `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`, plus `ADD_REACTIONS` when the
/// emoji is not yet on the message; at most 20 distinct emoji per message. The emoji itself
/// was checked by the body validation (§8.5).
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub(crate) fn add(ctx: &mut Ctx<'_>, body: &ReactionAdd) -> Handled {
    let (view, msg) = target::target(ctx, body.message_id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    if !target::readable(ctx, &actor, &view, &msg)? {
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
