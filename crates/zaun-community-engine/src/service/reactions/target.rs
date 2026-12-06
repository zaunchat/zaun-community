//! The message a reaction command names (specification §8.5, §10.6).

use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::MessageId;

use crate::repo::messages;
use crate::repo::messages::MessageRecord;
use crate::service::messages::send::channel_of;
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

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

/// Whether `actor` may read `msg` in history: as `message.history`, including a lockdown's
/// `restrict_expensive` window (`message_history::readable`).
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
    crate::service::messages::history::readable(ctx, actor, view, msg)
}
