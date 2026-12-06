//! `reaction.remove` (specification §8.5, permissions §4.5).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::ReactionRemove;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, ReactionChanged};
use zaun_community_protocol::permissions::members as checks;

use crate::service::reactions::target;
use crate::service::{Actor, Ctx, Handled, ServiceError, ok};

/// `reaction.remove`: one's own with `VIEW_CHANNEL`; someone else's with `VIEW_CHANNEL` +
/// `MANAGE_MESSAGES` and H1 (never the owner's, unless by the owner).
///
/// # Errors
/// `NOT_FOUND` (also for a reaction that does not exist), `FORBIDDEN`, `TIMED_OUT`,
/// `INTERNAL`.
pub(crate) fn remove(ctx: &mut Ctx<'_>, body: &ReactionRemove) -> Handled {
    let (view, msg) = target::target(ctx, body.message_id)?;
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
