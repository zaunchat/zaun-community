//! `attachment.keep` (specification §8.5): a member with `KEEP_FILES` in the channel makes a
//! relay-only attachment permanent before it expires. The host fetches the file from the
//! member's upload (it holds the sender description, so it adds itself a recipient), checks
//! its size and SHA3-256, and stores it; the channel hears `attachment.updated`.

use serde_json::json;
use zaun_community_protocol::command::attachment::Keep;

use crate::RelayQuery;
use crate::prelude::*;
use crate::repo::attachments::State;
use crate::repo::{attachments, messages};
use crate::service::attachments::upload::{busy, limits, no_storage};
use crate::service::messages::history::readable;
use crate::service::messages::send::channel_of;
use crate::transport::{Control, FileRef, RelayFile};

/// `attachment.keep`: answers the attachment as it is now; the fetch follows.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `FORBIDDEN` (`missing: KEEP_FILES`, or `reason: "no_storage"`),
/// `NOT_FOUND`, `CONFLICT{invalid_state | limit_reached}`, `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub fn keep(ctx: &mut Ctx<'_>, body: &Keep) -> Handled {
    let limits = limits(ctx)?;
    if !limits.keep {
        return Err(no_storage());
    }
    let ch = channel_of(ctx)?;
    let actor = ctx.actor()?.clone();
    let view = ctx.visible_channel(ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let not_found = || ServiceError::from(ErrorBody::not_found());
    let rec = attachments::get(ctx.tx, actor.community, body.attachment_id)?
        .filter(|r| r.channel == ch)
        .ok_or_else(not_found)?;
    let message = rec.message.ok_or_else(not_found)?;
    let m = messages::get(ctx.tx, actor.community, message)?.ok_or_else(not_found)?;
    if !readable(ctx, &actor, &view, &m)? {
        return Err(not_found());
    }
    match rec.state {
        // Kept already, or being fetched: nothing more to do.
        State::Stored => return ok(&rec.object()),
        State::Relay if rec.accepted => return ok(&rec.object()),
        State::Relay => {}
        State::Expired | State::Receiving => {
            return Err(ErrorBody::conflict(Reason::InvalidState).into());
        }
    }
    if rec.size > limits.max_bytes {
        return Err(ErrorBody::payload_too_large(limits.max_bytes).into());
    }
    let used = attachments::bytes_used(ctx.tx, actor.community)?;
    if used.saturating_add(rec.size) > limits.community_bytes
        || attachments::transfers(ctx.tx)? >= limits.transfers
    {
        return Err(busy());
    }
    let (Some(sender), Some(expires_at)) = (
        attachments::sender(ctx.tx, actor.community, rec.id)?,
        rec.expires_at,
    ) else {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    };
    // The host downloads these bytes itself: the description must still name only servers of
    // its current list, within its current limit.
    let query = RelayQuery {
        description: &sender,
        size: rec.size,
        max_bytes: limits.max_bytes,
        file_servers: &ctx.host.file_servers,
    };
    if ctx
        .host
        .relay_check
        .is_none_or(|check| check(&query).is_err())
    {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    attachments::start_keep(ctx.tx, actor.community, rec.id, actor.id())?;
    ctx.audit(
        "attachment.keep",
        ("message", Some(message.as_bytes().to_vec())),
        Some(ch),
        None,
        &json!({ "attachment_id": rec.id.to_b64(), "size": rec.size }),
    )?;
    ctx.changes.controls.push(Control::FetchRelay {
        file: FileRef {
            community: actor.community,
            attachment: rec.id,
        },
        relay: RelayFile {
            sender,
            size: rec.size,
            expires_at,
        },
    });
    ok(&rec.object())
}
