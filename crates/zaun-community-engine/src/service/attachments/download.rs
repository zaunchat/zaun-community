//! `attachment.download` (specification §8.5, "Attachments").

use zaun_community_protocol::command::attachment::Download;

use crate::prelude::*;
use crate::repo::attachments::State;
use crate::repo::{attachments, messages};
use crate::service::attachments::upload::{busy, limits};
use crate::service::messages::history::readable;
use crate::service::messages::send::channel_of;
use crate::transport::{FileRef, RelayFile};

/// `attachment.download`: answers the attachment object, then the host sends the file: its
/// own copy of a kept one, or a recipient of the member's upload of a relay-only one (until
/// it expires). A bot without `message_content` downloads only from messages that concern it
/// (`NOT_FOUND` otherwise).
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `FORBIDDEN`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn download(ctx: &mut Ctx<'_>, body: &Download) -> Handled {
    let limits = limits(ctx)?;
    let ch = channel_of(ctx)?;
    let actor = ctx.actor()?.clone();
    // A channel the member cannot view does not exist for it (§11, permissions §6).
    let view = ctx.visible_channel(ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let not_found = || ServiceError::from(ErrorBody::not_found());
    let rec = attachments::get(ctx.tx, actor.community, body.attachment_id)?
        .filter(|r| r.channel == ch && matches!(r.state, State::Stored | State::Relay))
        .ok_or_else(not_found)?;
    let message = rec.message.ok_or_else(not_found)?;
    let m = messages::get(ctx.tx, actor.community, message)?.ok_or_else(not_found)?;
    if !readable(ctx, &actor, &view, &m)? {
        return Err(not_found());
    }
    // A bot without `message_content` gets only the files of messages it reads whole: its
    // own, ones that mention it or reply to it, and DMs (§8.13, as message events).
    if crate::service::messages::history::strips(ctx, &actor, &view)?
        && !crate::distrib::strip::concerns(ctx.tx, actor.community, actor.id(), &m)?
    {
        return Err(not_found());
    }
    if attachments::member_sends(ctx.tx, actor.community, actor.id())? >= limits.member_downloads
        || attachments::transfers(ctx.tx)? >= limits.transfers
    {
        return Err(busy());
    }
    let conn_ref = ctx.session.conn_id.to_string();
    attachments::add_send(
        ctx.tx,
        actor.community,
        rec.id,
        &conn_ref,
        actor.id(),
        ctx.now_ms,
    )?;
    // A relay-only file goes from the member's upload: the host adds the reader a recipient.
    let relay = match (rec.state, rec.expires_at) {
        (State::Relay, Some(expires_at)) => {
            let sender =
                attachments::sender(ctx.tx, actor.community, rec.id)?.ok_or_else(not_found)?;
            Some(RelayFile {
                sender,
                size: rec.size,
                expires_at,
            })
        }
        _ => None,
    };
    let file = FileRef {
        community: actor.community,
        attachment: rec.id,
    };
    ctx.changes.send_file = Some((file, relay));
    ok(&rec.object())
}
