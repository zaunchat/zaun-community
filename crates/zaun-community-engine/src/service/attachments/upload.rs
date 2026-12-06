//! `attachment.upload` (specification §8.5, "Attachments"), the limits `attachment.download`
//! shares, and
//! the `attachment.updated` event the host sends the uploader without a command.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::attachment::{Upload, Uploading};
use zaun_community_protocol::command::object::{Attachment, Availability, UploadFailure};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::AttachmentId;
use zaun_community_protocol::model::ChannelKind;

use crate::AttachmentLimits;
use crate::repo::attachments::{AttachmentRecord, State};
use crate::repo::{attachments, counters, events};
use crate::service::messages::send::channel_of;
use crate::service::{Audience, Ctx, Handled, ServiceError, event_envelope, ok, resolve_audience};

pub(crate) fn limits(ctx: &Ctx<'_>) -> Result<AttachmentLimits, ServiceError> {
    ctx.host
        .attachments
        .ok_or_else(|| ErrorBody::unsupported_feature("attachments").into())
}

pub(crate) fn busy() -> ServiceError {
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
