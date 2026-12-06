//! `message.delete` (specification §8.5).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{Delete, Sequenced};
use zaun_community_protocol::event::{Event, MessageDeleted};
use zaun_community_protocol::permissions::members as checks;

use crate::repo::messages;
use crate::service::messages::edit::live_message;
use crate::service::{Actor, Ctx, Handled, ServiceError, ok};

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
