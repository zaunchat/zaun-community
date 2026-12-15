//! Member profiles (specification §8.3 "Profiles"): a bio and a banner per community.
//! `member.banner.upload` stages the banner in pieces as `member.avatar.upload` does,
//! `member.profile.set` sets or removes the actor's bio and banner, and `member.profile.reset`
//! lets the nickname moderator remove another member's. Banner images live in the expression
//! store by hash, beside avatars; `expression.fetch` serves them.

use serde_json::json;
use zaun_community_protocol::banner::{check, clamp_focus};
use zaun_community_protocol::command::expression::Uploaded;
use zaun_community_protocol::command::member::{BannerUpload, ProfileReset, ProfileSet};
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::permissions::members as checks;

use crate::prelude::*;
use crate::repo::expressions::uploads::Staging;
use crate::repo::members::profile;
use crate::service::expressions::upload::stage;
use crate::service::members::avatar::{announce, bytes, described, keep_staged, refused};
use crate::service::members::view::{self, Viewer};

/// `member.banner.upload`: `CHANGE_NICKNAME`; one banner image staged per member, an hour
/// after its last piece.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{invalid_state}` (a piece after a gap),
/// `BAD_REQUEST{sha3_256}` (the whole image has another hash), `INTERNAL`.
pub(crate) fn upload(ctx: &mut Ctx<'_>, body: &BannerUpload) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    ok(&Uploaded {
        received: stage(ctx, Staging::Banner, &body.0)?,
    })
}

/// `member.profile.set`: `CHANGE_NICKNAME`, one's own bio and banner only. The banner must be
/// the actor's whole staged banner upload (or an image the community already keeps) and pass
/// the banner's checks; `null` removes a field, an absent one stays. `banner_focus` (clamped
/// to 0–100) needs a banner, else `CONFLICT{invalid_state}`; a new banner starts unfocused. Others get
/// `member.updated` (live) when something changed. An old banner image goes once nothing uses
/// it.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{invalid_state}` (no whole image with that hash),
/// `BAD_REQUEST{bio | mime | image | animated | width | height}`, `PAYLOAD_TOO_LARGE`,
/// `INTERNAL`.
pub(crate) fn set(ctx: &mut Ctx<'_>, body: &ProfileSet) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let (c, m, now) = (actor.community, actor.id(), ctx.now_ms);
    // A focus needs a banner to focus: the one set now, or the one there is.
    let focus = match body.banner_focus {
        Patch::Keep => None,
        Patch::Clear => Some(None),
        Patch::Set(v) => Some(Some(clamp_focus(v))),
    };
    let has_banner = match &body.banner {
        Patch::Keep => profile::banner(ctx.tx, c, m)?.is_some(),
        Patch::Clear => false,
        Patch::Set(_) => true,
    };
    if focus.is_some() && !has_banner {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    // The banner first: a refused image changes nothing.
    let banner = match &body.banner {
        Patch::Keep => None,
        Patch::Clear => Some(None),
        Patch::Set(image) => {
            let (bytes, staged) = bytes(ctx, Staging::Banner, image)?;
            let info = check(&bytes, image.declared()).map_err(refused)?;
            if staged {
                keep_staged(ctx, Staging::Banner, image, &bytes)?;
            }
            Some(Some(described(image, &info, &bytes)))
        }
    };
    let mut changed = match &body.bio {
        Patch::Keep => false,
        Patch::Clear => profile::set_bio(ctx.tx, c, m, None, now)?,
        Patch::Set(bio) => profile::set_bio(ctx.tx, c, m, Some(bio), now)?,
    };
    match banner {
        None => {}
        Some(None) => changed |= profile::delete_banner(ctx.tx, c, m)?,
        Some(Some(new)) => {
            if profile::banner(ctx.tx, c, m)?.as_ref() != Some(&new) {
                profile::set_banner(ctx.tx, c, m, &new, now)?;
                changed = true;
            }
        }
    }
    if let Some(focus) = focus {
        changed |= profile::set_banner_focus(ctx.tx, c, m, focus)?;
    }
    if !changed {
        let viewer = Viewer::of(ctx)?;
        return ok(&view::object(ctx.tx, c, &actor.member, viewer)?);
    }
    announce(ctx, m)
}

/// `member.profile.reset`: `MANAGE_NICKNAMES`, H1 and H2 (permissions §4.3), as resetting an
/// avatar. Removes the target's bio, banner or both; others get `member.updated` (live).
/// Audited, also when there was nothing to remove (the moderator acted).
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub(crate) fn reset(ctx: &mut Ctx<'_>, body: &ProfileReset) -> Handled {
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let other = body.member_id != actor.id();
    ctx.require(None, other, Permissions::empty())?;
    let target = view::target(ctx, body.member_id)?;
    checks::nickname(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    let (c, t) = (actor.community, target.id());
    let mut changes = serde_json::Map::new();
    let mut changed = false;
    if body.bio {
        let old = profile::bio(ctx.tx, c, t)?;
        changed |= profile::set_bio(ctx.tx, c, t, None, now)?;
        changes.insert("bio".into(), json!([old, null]));
    }
    if body.banner {
        let old = profile::banner(ctx.tx, c, t)?;
        changed |= profile::delete_banner(ctx.tx, c, t)?;
        let old = old.map(|b| zaun_community_protocol::b64::encode(&b.hash));
        changes.insert("banner".into(), json!([old, null]));
    }
    ctx.audit(
        "member.profile.reset",
        ("member", Some(t.as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &serde_json::Value::Object(changes),
    )?;
    if !changed {
        let viewer = Viewer::of(ctx)?;
        return ok(&view::object(ctx.tx, c, &target.member, viewer)?);
    }
    announce(ctx, t)
}
