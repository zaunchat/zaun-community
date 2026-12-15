//! Member avatars (specification §8.3 "Avatars"): `member.avatar.upload` stages the image in
//! pieces as `expression.upload` does, `member.avatar.set` makes it (or nothing) the actor's
//! avatar, and `member.avatar.reset` lets a moderator remove another member's. The images
//! live in the expression store by hash; `expression.fetch` serves them.

use serde_json::json;
use zaun_community_protocol::avatar::{Refusal, check};
use zaun_community_protocol::command::expression::Uploaded;
use zaun_community_protocol::command::member::{AvatarImage, AvatarReset, AvatarSet, AvatarUpload};
use zaun_community_protocol::command::object::Avatar;
use zaun_community_protocol::expression::{ImageError, ImageInfo};
use zaun_community_protocol::permissions::members as checks;

use crate::prelude::*;
use crate::repo::expressions::uploads::{self, Staging};
use crate::repo::members;
use crate::repo::members::avatar;
use crate::service::expressions::store_error;
use crate::service::expressions::upload::stage;
use crate::service::members::view::{self, Viewer};

/// `member.avatar.upload`: `CHANGE_NICKNAME`; one avatar image staged per member, an hour
/// after its last piece.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{invalid_state}` (a piece after a gap),
/// `BAD_REQUEST{sha3_256}` (the whole image has another hash), `INTERNAL`.
pub(crate) fn upload(ctx: &mut Ctx<'_>, body: &AvatarUpload) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    ok(&Uploaded {
        received: stage(ctx, Staging::Avatar, &body.0)?,
    })
}

/// The error for an image the avatar (or a banner, or a community picture) does not take.
pub(crate) fn refused(r: Refusal) -> ServiceError {
    match r {
        Refusal::TooLarge(limit) => ErrorBody::payload_too_large(limit).into(),
        Refusal::Image(ImageError::Mismatch | ImageError::Unsupported) => {
            ErrorBody::bad_request(Some("mime")).into()
        }
        Refusal::Image(_) => ErrorBody::bad_request(Some("image")).into(),
        Refusal::Declared(field) => ErrorBody::bad_request(Some(field)).into(),
    }
}

/// The bytes `image` names: an image this community already keeps under that hash (another
/// avatar's, a banner's, a community picture's or an expression's), or the actor's whole
/// staged upload in `staging`. `true` when it is the staged one, which the caller stores
/// ([`keep_staged`]).
pub(crate) fn bytes(
    ctx: &Ctx<'_>,
    staging: Staging,
    image: &AvatarImage,
) -> Result<(Vec<u8>, bool), ServiceError> {
    let actor = ctx.actor()?;
    let (c, m) = (actor.community, actor.id());
    let hash: [u8; 32] = image.sha3_256.as_slice().try_into().unwrap_or([0; 32]);
    if crate::repo::expressions::image(ctx.tx, c, &hash)?.is_some() {
        // Every picture's cap is at most an animated avatar's.
        let max = usize::try_from(zaun_community_protocol::avatar::ANIMATED_BYTES_MAX)
            .unwrap_or(usize::MAX);
        let store = &ctx.host.expression_store.0;
        // One byte more than any avatar: an image over the cap is refused, not cut.
        if let Some(b) = store
            .read(c, &hash, 0, max.saturating_add(1))
            .map_err(|e| store_error(&e))?
        {
            return Ok((b, false));
        }
    }
    match uploads::get(ctx.tx, staging, c, m)? {
        Some(s) if s.sha3_256 == image.sha3_256 && s.data.len() as u64 == s.size => {
            Ok((s.data, true))
        }
        Some(_) | None => Err(ErrorBody::conflict(Reason::InvalidState).into()),
    }
}

/// The wire object of a checked picture.
pub(crate) fn described(image: &AvatarImage, info: &ImageInfo, bytes: &[u8]) -> Avatar {
    Avatar {
        hash: image.sha3_256.clone(),
        mime: info.format.mime().to_owned(),
        animated: info.animated,
        width: info.width,
        height: info.height,
        size: bytes.len() as u64,
    }
}

/// Stores a checked staged picture in the expression store and drops its staging row.
///
/// # Errors
/// `INTERNAL`.
pub(crate) fn keep_staged(
    ctx: &mut Ctx<'_>,
    staging: Staging,
    image: &AvatarImage,
    bytes: &[u8],
) -> Result<(), ServiceError> {
    let actor = ctx.actor()?;
    let (c, m) = (actor.community, actor.id());
    // Written before the commit: a crash between leaves a file the sweep removes.
    let hash: [u8; 32] = image.sha3_256.as_slice().try_into().unwrap_or([0; 32]);
    let store = &ctx.host.expression_store.0;
    store.put(c, &hash, bytes).map_err(|e| store_error(&e))?;
    uploads::delete(ctx.tx, staging, c, m)?;
    Ok(())
}

/// Tells every other admitted member (live) and answers with the member as the actor sees it.
pub(crate) fn announce(ctx: &mut Ctx<'_>, m: MemberId) -> Handled {
    let c = ctx.community()?;
    let rec = members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let public = view::object(ctx.tx, c, &rec, Viewer::PUBLIC)?;
    let actor = ctx.actor()?.id();
    ctx.emit_live(
        Audience::Admitted {
            except: Some(actor),
        },
        &Event::MemberUpdated(public),
    )?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}

/// `member.avatar.set`: `CHANGE_NICKNAME`, one's own avatar only. The image must be the
/// actor's whole staged upload (or one the community already keeps) and pass the avatar's
/// checks; `image: null` removes the avatar. Others get `member.updated` (live) when it
/// changed. The old image goes once nothing uses it.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{invalid_state}` (no whole image with that hash),
/// `BAD_REQUEST{mime | image | animated | width | height}`, `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub(crate) fn set(ctx: &mut Ctx<'_>, body: &AvatarSet) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let (c, m) = (actor.community, actor.id());
    let Some(image) = &body.image else {
        if !avatar::delete(ctx.tx, c, m)? {
            let viewer = Viewer::of(ctx)?;
            return ok(&view::object(ctx.tx, c, &actor.member, viewer)?);
        }
        return announce(ctx, m);
    };
    let (bytes, staged) = bytes(ctx, Staging::Avatar, image)?;
    let info = check(&bytes, image.declared()).map_err(refused)?;
    let new = described(image, &info, &bytes);
    if staged {
        keep_staged(ctx, Staging::Avatar, image, &bytes)?;
    }
    if avatar::get(ctx.tx, c, m)?.as_ref() == Some(&new) {
        let viewer = Viewer::of(ctx)?;
        return ok(&view::object(ctx.tx, c, &actor.member, viewer)?);
    }
    avatar::set(ctx.tx, c, m, &new, ctx.now_ms)?;
    announce(ctx, m)
}

/// `member.avatar.reset`: `MANAGE_NICKNAMES`, H1 and H2 (permissions §4.3), as renaming
/// another member. Removes the target's avatar; others get `member.updated` (live).
/// Audited, also when there was none to remove (the moderator acted).
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub(crate) fn reset(ctx: &mut Ctx<'_>, body: &AvatarReset) -> Handled {
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let other = body.member_id != actor.id();
    ctx.require(None, other, Permissions::empty())?;
    let target = view::target(ctx, body.member_id)?;
    checks::nickname(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    let c = actor.community;
    let old = avatar::get(ctx.tx, c, target.id())?;
    avatar::delete(ctx.tx, c, target.id())?;
    ctx.audit(
        "member.avatar.reset",
        ("member", Some(target.id().as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "avatar": [old.as_ref().map(|a| zaun_community_protocol::b64::encode(&a.hash)), null] }),
    )?;
    if old.is_none() {
        let viewer = Viewer::of(ctx)?;
        return ok(&view::object(ctx.tx, c, &target.member, viewer)?);
    }
    announce(ctx, target.id())
}
