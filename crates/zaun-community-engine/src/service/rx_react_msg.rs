//! The message a reaction command names (specification §8.5, §10.6).

use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::model::HistoryAccess;

use crate::repo::messages::{self, MessageRecord};
use crate::repo::{channels, counters};
use crate::service::message::channel_of;
use crate::service::message_history::policy_low;
use crate::service::{Actor, ChannelView, Ctx, ServiceError, floor_of};

/// The envelope's channel (visible to the actor) and live message `id` in it; `NOT_FOUND`
/// when the channel is hidden or missing, or the message is missing, deleted or elsewhere.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `NOT_BOUND`, `INTERNAL`.
pub fn target(ctx: &Ctx<'_>, id: MessageId) -> Result<(ChannelView, MessageRecord), ServiceError> {
    let view = ctx.visible_channel(channel_of(ctx)?)?;
    match messages::get(ctx.tx, ctx.community()?, id)? {
        Some(m) if m.channel_id == view.id() && m.content.is_some() => Ok((view, m)),
        _ => Err(ErrorBody::not_found().into()),
    }
}

/// Whether `actor` may read `msg` in history: above its floor and allowed by both the
/// message's stamped history policy and the current one (§10.6), as `message.history`.
///
/// SPEC: §8.5 does not say whether a reaction may target a message the member cannot read in
/// history; it may not, so a reaction never reveals a message hidden by the floor.
///
/// # Errors
/// SQLite errors (`INTERNAL`).
pub fn readable(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    msg: &MessageRecord,
) -> Result<bool, ServiceError> {
    let ch = view.id();
    let head = counters::channel(ctx.tx, actor.community, ch)?.head;
    let floor = floor_of(ctx.tx, actor, ch)?.max(policy_low(view.rec.history, head));
    if msg.created_seq <= floor {
        return Ok(false);
    }
    let stamped = if msg.policy_rev == view.rec.history_rev {
        view.rec.history
    } else {
        // A missing revision fails closed, as in `message.history`.
        channels::policy(ctx.tx, actor.community, ch, msg.policy_rev)?
            .unwrap_or(HistoryAccess::LastN(0))
    };
    Ok(msg.created_seq > policy_low(stamped, head))
}
