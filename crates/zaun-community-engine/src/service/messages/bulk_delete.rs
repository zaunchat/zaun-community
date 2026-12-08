//! `message.bulk_delete` (specification §8.5).

use serde_json::json;
use zaun_community_protocol::command::message::{BulkDelete, BulkDeleted};
use zaun_community_protocol::event::MessagesBulkDeleted;
use zaun_community_protocol::permissions::members as checks;

use crate::prelude::*;
use crate::repo::messages;
use crate::service::messages::send::channel_of;

/// `message.bulk_delete`: `MANAGE_MESSAGES` in the channel, and H1 against the author of
/// every message to delete that is not the actor's (one refusal fails the whole command).
/// Ids that name no live message of the envelope's channel are skipped. The rest are
/// tombstoned (their stored events redacted) and announced in one `messages.bulk_deleted`;
/// audited once, with the count.
///
/// # Errors
/// `NOT_FOUND` (the channel), `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub fn bulk_delete(ctx: &mut Ctx<'_>, body: &BulkDelete) -> Handled {
    let view = ctx.visible_channel(channel_of(ctx)?)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let now = ctx.now_ms;
    let mut found = Vec::with_capacity(body.message_ids.len());
    let mut checked: Vec<MemberId> = Vec::new();
    for &id in &body.message_ids {
        let Some(msg) = messages::get(ctx.tx, c, id)? else {
            continue;
        };
        if msg.channel_id != view.id() || msg.content.is_none() {
            continue;
        }
        if msg.author != actor.id() && !checked.contains(&msg.author) {
            let author = Actor::load(ctx.tx, c, msg.author, now)?
                .ok_or_else(|| ServiceError::Internal("author missing".into()))?;
            checks::moderate_content(&actor.party(now), &author.party(now))
                .map_err(|r| ctx.refuse(&r))?;
            checked.push(msg.author);
        }
        found.push(id);
    }
    for &id in &found {
        messages::tombstone(ctx.tx, c, id, now)?;
    }
    if found.is_empty() {
        return ok(&BulkDeleted {
            message_ids: found,
            sequence: None,
        });
    }
    let event = Event::MessagesBulkDeleted(MessagesBulkDeleted {
        message_ids: found.clone(),
    });
    let sequence = ctx.emit_channel(view.id(), &event)?;
    ctx.audit(
        "message.bulk_delete",
        ("channel", Some(view.id().as_bytes().to_vec())),
        Some(view.id()),
        body.reason.clone(),
        &json!({ "count": [null, found.len()] }),
    )?;
    ok(&BulkDeleted {
        message_ids: found,
        sequence: Some(sequence),
    })
}
