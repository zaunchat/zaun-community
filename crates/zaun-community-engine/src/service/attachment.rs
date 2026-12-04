//! `attachment.upload` and `attachment.download` (specification §8.5, "Attachments"), and
//! the `attachment.updated` event the host sends the uploader without a command.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::attachment::{Download, Upload, Uploading};
use zaun_community_protocol::command::object::{Attachment, Availability, UploadFailure};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::AttachmentId;
use zaun_community_protocol::model::ChannelKind;

use super::message::channel_of;
use super::message_history::readable;
use super::{
    Audience, ChannelView, Ctx, Handled, ServiceError, event_envelope, ok, resolve_audience,
};

use crate::AttachmentLimits;
use crate::repo::attachments::{self, AttachmentRecord, State};
use crate::repo::{counters, events, messages};
use crate::transport::FileRef;

fn limits(ctx: &Ctx<'_>) -> Result<AttachmentLimits, ServiceError> {
    ctx.host
        .attachments
        .ok_or_else(|| ErrorBody::unsupported_feature("attachments").into())
}

fn busy() -> ServiceError {
    ErrorBody::conflict(Reason::LimitReached).into()
}

/// `attachment.upload`: records the declared file and waits for it.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST`,
/// `PAYLOAD_TOO_LARGE`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn upload(ctx: &mut Ctx<'_>, body: &Upload) -> Handled {
    let limits = limits(ctx)?;
    let ch = channel_of(ctx)?;
    let view = ctx.visible_channel(ch)?;
    if view.rec.kind == ChannelKind::Category {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    ctx.require(Some(&view), false, Permissions::empty())?;
    if body.size > limits.max_bytes {
        return Err(ErrorBody::payload_too_large(limits.max_bytes).into());
    }
    let actor = ctx.actor()?.clone();
    let used = attachments::bytes_used(ctx.tx, actor.community)?;
    if used.saturating_add(body.size) > limits.community_bytes {
        return Err(busy());
    }
    if attachments::transfers(ctx.tx)? >= limits.transfers {
        return Err(busy());
    }
    let sha3_256: [u8; 32] = body
        .sha3_256
        .as_slice()
        .try_into()
        .map_err(|_| ErrorBody::bad_request(Some("sha3_256")))?;
    let id = ctx.new_id(AttachmentId::random)?;
    let expires_at = ctx.now_ms.saturating_add(limits.upload_window_ms);
    let rec = AttachmentRecord {
        community: actor.community,
        id,
        channel: ch,
        uploader: actor.id(),
        message: None,
        name: body.name.clone(),
        mime: body.mime.clone(),
        size: body.size,
        sha3_256,
        state: State::Receiving,
        accepted: false,
        deadline: Some(expires_at),
    };
    attachments::insert_upload(ctx.tx, &rec, ctx.now_ms)?;
    ok(&Uploading {
        attachment_id: id,
        expires_at,
    })
}

/// `attachment.download`: answers the attachment object, then the host sends the file.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `FORBIDDEN`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn download(ctx: &mut Ctx<'_>, body: &Download) -> Handled {
    let limits = limits(ctx)?;
    let ch = channel_of(ctx)?;
    let actor = ctx.actor()?.clone();
    let view = ChannelView::load(ctx.tx, actor.community, ch)?
        .filter(|v| !v.hides_from(actor.id()))
        .ok_or_else(ErrorBody::not_found)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let not_found = || ServiceError::from(ErrorBody::not_found());
    let rec = attachments::get(ctx.tx, actor.community, body.attachment_id)?
        .filter(|r| r.channel == ch && r.state == State::Stored)
        .ok_or_else(not_found)?;
    let message = rec.message.ok_or_else(not_found)?;
    let m = messages::get(ctx.tx, actor.community, message)?.ok_or_else(not_found)?;
    if !readable(ctx, &actor, &view, &m)? {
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
    ctx.changes.send_file = Some(FileRef {
        community: actor.community,
        attachment: rec.id,
    });
    ok(&rec.object())
}

/// What the uploader hears about an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadOutcome {
    /// The host holds the bytes.
    Stored,
    /// Stored, then removed before any message carried it.
    Removed,
    /// Never stored.
    Failed(UploadFailure),
}

/// `attachment.updated` (host-initiated, `actor_id` null) on the uploader's member stream.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn notify_uploader(
    tx: &Connection,
    rec: &AttachmentRecord,
    outcome: UploadOutcome,
    now: u64,
) -> Result<(), ServiceError> {
    let c = rec.community;
    let recipients = resolve_audience(tx, c, &Audience::Members(vec![rec.uploader]), now)?;
    if recipients.is_empty() {
        return Ok(());
    }
    let object = match outcome {
        UploadOutcome::Stored => rec.object_as(Availability::Stored),
        UploadOutcome::Removed => rec.object_as(Availability::Removed),
        UploadOutcome::Failed(why) => Attachment {
            failure: Some(why),
            ..rec.object_as(Availability::Failed)
        },
    };
    let event = Event::AttachmentUpdated(object);
    let json = event_envelope(&event, c, None, "member", now, None)?;
    let id = events::insert(tx, c, None, event.name(), &json, now)?;
    for r in recipients {
        let seq = counters::next_member(tx, c, r)?;
        events::journal(tx, c, r, seq, id)?;
    }
    Ok(())
}
