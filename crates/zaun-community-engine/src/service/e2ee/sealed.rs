//! Sealed messages (specification §8.18): what the host checks of a message it cannot read.

use zaun_community_protocol::command::object::Opaque;
use zaun_community_protocol::crypto::mls::ds::sealed_epoch;
use zaun_community_protocol::error_code::ErrorCode;

use crate::prelude::*;
use crate::repo::e2ee;
use crate::service::e2ee::commit::stale;
use crate::service::resolve_audience_among;

/// Checks a post's or edit's `sealed` against its channel. An ordinary channel takes none; an
/// encrypted one requires one, from a group member, of the group's current epoch, while no
/// member who lost access is still in the group. Returns the sealed body and its epoch.
///
/// # Errors
/// `BAD_REQUEST{sealed}`, `EPOCH_STALE`, `COMMIT_REQUIRED`, `FORBIDDEN` (not in the group).
pub(crate) fn check(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    sealed: Option<&Opaque>,
) -> Result<Option<(Opaque, u64)>, ServiceError> {
    let sealed = match (view.rec.encrypted, sealed) {
        (false, None) => return Ok(None),
        (false, Some(_)) | (true, None) => {
            return Err(ErrorBody::bad_request(Some("sealed")).into());
        }
        (true, Some(s)) => s,
    };
    let c = ctx.community()?;
    let ch = view.id();
    let epoch = e2ee::epoch(ctx.tx, c, ch)?.ok_or_else(stale)?;
    let given = sealed_epoch(ch, &sealed.0)
        .map_err(|_| ServiceError::from(ErrorBody::bad_request(Some("sealed"))))?;
    if given != epoch {
        return Err(stale());
    }
    let members = e2ee::members(ctx.tx, c, ch)?;
    if !members.contains(&ctx.actor()?.id()) {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    if pending_removal(ctx, c, ch, &members)? {
        return Err(ErrorBody::new(ErrorCode::CommitRequired, "a removal is due first").into());
    }
    Ok(Some((sealed.clone(), given)))
}

/// Whether a group member may no longer view the channel (and must be removed first).
fn pending_removal(
    ctx: &Ctx<'_>,
    c: CommunityId,
    ch: ChannelId,
    members: &[MemberId],
) -> Result<bool, ServiceError> {
    let viewers = resolve_audience_among(
        ctx.tx,
        c,
        &Audience::ChannelViewers(ch),
        ctx.now_ms,
        members,
    )?;
    Ok(viewers.len() < members.len())
}
