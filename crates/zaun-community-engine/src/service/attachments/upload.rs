//! `attachment.upload` (specification §8.5, "Attachments") and its kept path, and the limits
//! `attachment.download` and `attachment.keep` share.

use zaun_community_protocol::command::attachment::{Upload, Uploading};
use zaun_community_protocol::ids::AttachmentId;
use zaun_community_protocol::model::ChannelKind;

use crate::AttachmentLimits;
use crate::prelude::*;
use crate::repo::attachments;
use crate::repo::attachments::{AttachmentRecord, State};
use crate::service::messages::send::channel_of;

pub(crate) fn limits(ctx: &Ctx<'_>) -> Result<AttachmentLimits, ServiceError> {
    ctx.host
        .attachments
        .ok_or_else(|| ErrorBody::unsupported_feature("attachments").into())
}

pub(crate) fn busy() -> ServiceError {
    ErrorBody::conflict(Reason::LimitReached).into()
}

/// `attachment.upload`: a relay-only upload is taken at once from its sender description; a
/// kept one (`keep: true`) is recorded and its file awaited. A hosted bot's upload is kept
/// without `KEEP_FILES`: it runs on the host and has no file servers of its own (§8.5).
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
    let hosted = ctx.session.local;
    if body.keep && !hosted && !limits.keep {
        return Err(no_storage());
    }
    let keep_bit = if body.keep && !hosted {
        Permissions::KEEP_FILES
    } else {
        Permissions::empty()
    };
    ctx.require(Some(&view), false, keep_bit)?;
    if body.size > limits.max_bytes {
        return Err(ErrorBody::payload_too_large(limits.max_bytes).into());
    }
    let sha3_256: [u8; 32] = body
        .sha3_256
        .as_slice()
        .try_into()
        .map_err(|_| ErrorBody::bad_request(Some("sha3_256")))?;
    let actor = ctx.actor()?.clone();
    let id = ctx.new_id(AttachmentId::random)?;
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
        deadline: None,
        expires_at: None,
        media: body.media.clone(),
    };
    match &body.file {
        Some(file) => super::relay::upload(ctx, rec, file, &limits),
        None => kept(ctx, rec, &limits),
    }
}

/// `FORBIDDEN{reason:"no_storage"}`: this host keeps no files.
pub(crate) fn no_storage() -> ServiceError {
    ErrorBody::forbidden(None, Some(Reason::NoStorage)).into()
}

/// A kept upload: the quota and a transfer slot, then the file is awaited.
fn kept(ctx: &mut Ctx<'_>, mut rec: AttachmentRecord, limits: &AttachmentLimits) -> Handled {
    let used = attachments::bytes_used(ctx.tx, rec.community)?;
    if used.saturating_add(rec.size) > limits.community_bytes {
        return Err(busy());
    }
    if attachments::transfers(ctx.tx)? >= limits.transfers {
        return Err(busy());
    }
    let expires_at = ctx.now_ms.saturating_add(limits.upload_window_ms);
    rec.deadline = Some(expires_at);
    attachments::insert_upload(ctx.tx, &rec, ctx.now_ms)?;
    ok(&Uploading {
        attachment_id: rec.id,
        expires_at,
        attachment: None,
    })
}
