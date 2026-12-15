//! `community.update` (specification §8.1, permissions §5): the host-managed profile only,
//! the community's icon and banner among it (§8.1 "Community pictures"), whose images
//! `community.picture.upload` stages.

use serde_json::{Map, Value, json};
use zaun_community_protocol::command::community::{
    PictureSlot, PictureUpload, ProfileResponse, Update,
};
use zaun_community_protocol::command::expression::Uploaded;
use zaun_community_protocol::command::member::AvatarImage;
use zaun_community_protocol::command::object::{Avatar, CommunityProfile};
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::model::ChannelKind;

use crate::prelude::*;
use crate::repo::communities;
use crate::repo::communities::pictures;
use crate::repo::expressions::uploads::Staging;
use crate::service::common::views;
use crate::service::community::checks::operated;
use crate::service::expressions::upload::stage;
use crate::service::members::avatar::{bytes, described, keep_staged, refused};

/// The staging table of a community picture slot.
const fn staging(slot: PictureSlot) -> Staging {
    match slot {
        PictureSlot::Icon => Staging::CommunityIcon,
        PictureSlot::Banner => Staging::CommunityBanner,
    }
}

/// `community.picture.upload`: `MANAGE_COMMUNITY`; one image staged per member and slot, an
/// hour after its last piece.
///
/// # Errors
/// `FORBIDDEN`, `HOST_NOT_AUTHORIZED`, `CONFLICT{invalid_state}` (a piece after a gap),
/// `BAD_REQUEST{sha3_256}`, `INTERNAL`.
pub(crate) fn picture_upload(ctx: &mut Ctx<'_>, body: &PictureUpload) -> Handled {
    operated(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    ok(&Uploaded {
        received: stage(ctx, staging(body.slot), &body.upload)?,
    })
}

/// The picture `image` names in `slot`, checked (an icon as an avatar, a banner as a member
/// banner) and stored when it was staged.
fn picture(
    ctx: &mut Ctx<'_>,
    slot: PictureSlot,
    image: &AvatarImage,
) -> Result<Avatar, ServiceError> {
    let (bytes, staged) = bytes(ctx, staging(slot), image)?;
    let info = match slot {
        PictureSlot::Icon => zaun_community_protocol::avatar::check(&bytes, image.declared()),
        PictureSlot::Banner => zaun_community_protocol::banner::check(&bytes, image.declared()),
    }
    .map_err(refused)?;
    if staged {
        keep_staged(ctx, staging(slot), image, &bytes)?;
    }
    Ok(described(image, &info, &bytes))
}

/// `community.update`: `MANAGE_COMMUNITY`; `system_channel_id` must name a non-category
/// channel the actor can view (`null` clears it); only the owner changes `review_failure`;
/// `icon` and `banner` name the actor's staged `community.picture.upload` of that slot (or an
/// image the community already keeps), `null` removes them. Emits `community.updated` and
/// audits.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND` (channel), `BAD_REQUEST{system_channel_id}` (a category),
/// `BAD_REQUEST{mime | image | animated | width | height}`, `PAYLOAD_TOO_LARGE`,
/// `CONFLICT{invalid_state}` (no whole image with that hash), `HOST_NOT_AUTHORIZED`,
/// `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let (c, rec) = operated(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let old = views::profile_with_pictures(ctx.tx, c, &rec)?;
    let mut new = old.clone();
    let focus = match body.banner_focus {
        Patch::Keep => None,
        Patch::Clear => Some(None),
        Patch::Set(v) => Some(Some(zaun_community_protocol::banner::clamp_focus(v))),
    };
    let has_banner = match &body.banner {
        Patch::Keep => old.banner.is_some(),
        Patch::Clear => false,
        Patch::Set(_) => true,
    };
    if focus.is_some() && !has_banner {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    match &body.system_channel_id {
        Patch::Keep => {}
        Patch::Clear => new.system_channel_id = None,
        Patch::Set(ch) => {
            // SPEC: a category carries no messages, so it cannot be the system channel.
            if ctx.visible_channel(*ch)?.rec.kind == ChannelKind::Category {
                return Err(ErrorBody::bad_request(Some("system_channel_id")).into());
            }
            new.system_channel_id = Some(*ch);
        }
    }
    if let Patch::Set(s) = body.default_slowmode_s {
        new.default_slowmode_s = s;
    }
    if let Patch::Set(f) = body.review_failure {
        // Whether a review bot that cannot answer lets posts through is the owner's call
        // alone (§8.13 "Review"), either way.
        if f != old.review_failure && !ctx.actor()?.is_owner {
            return Err(ErrorBody::forbidden(None, None).into());
        }
        new.review_failure = f;
    }
    for (slot, patch) in [
        (PictureSlot::Icon, &body.icon),
        (PictureSlot::Banner, &body.banner),
    ] {
        let value = match patch {
            Patch::Keep => continue,
            Patch::Clear => None,
            Patch::Set(image) => Some(picture(ctx, slot, image)?),
        };
        let was = match slot {
            PictureSlot::Icon => &old.icon,
            PictureSlot::Banner => &old.banner,
        };
        if *was != value {
            pictures::set(ctx.tx, c, slot, value.as_ref(), ctx.now_ms)?;
        }
        match slot {
            PictureSlot::Icon => new.icon = value,
            PictureSlot::Banner => {
                if new.banner != value {
                    // A new banner starts in the middle.
                    new.banner_focus = None;
                }
                new.banner = value;
            }
        }
    }
    if let Some(focus) = focus {
        pictures::set_banner_focus(ctx.tx, c, focus)?;
        new.banner_focus = focus;
    }
    save(ctx, c, &rec.settings, old, new.clone())?;
    ok(&ProfileResponse { profile: new })
}

/// Clears the system channel when it is `ch` (being deleted), with the same event and audit
/// as `community.update`.
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(crate) fn clear_system_channel(ctx: &mut Ctx<'_>, ch: ChannelId) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let Some(rec) = communities::get(ctx.tx, c)? else {
        return Ok(());
    };
    let old = views::profile_with_pictures(ctx.tx, c, &rec)?;
    if old.system_channel_id != Some(ch) {
        return Ok(());
    }
    let new = CommunityProfile {
        system_channel_id: None,
        ..old.clone()
    };
    save(ctx, c, &rec.settings, old, new)
}

/// Writes the profile into `settings` (keeping any other key; the pictures are kept in
/// `community_pictures` instead), tells the admitted members and audits the changed fields
/// (a picture by its hash).
fn save(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    settings: &str,
    old: CommunityProfile,
    new: CommunityProfile,
) -> Result<(), ServiceError> {
    let mut map: Map<String, Value> = serde_json::from_str(settings).unwrap_or_default();
    let (old_json, new_json) = (audited(&old)?, audited(&new)?);
    let mut changes = Map::new();
    for key in ["icon", "banner", "banner_focus"] {
        if old_json.get(key) != new_json.get(key) {
            changes.insert(key.into(), json!([old_json.get(key), new_json.get(key)]));
        }
    }
    let stored = CommunityProfile {
        icon: None,
        banner: None,
        banner_focus: None,
        ..new.clone()
    };
    if let Value::Object(fields) = serde_json::to_value(&stored)? {
        for (key, value) in fields {
            if old_json.get(&key) != Some(&value) {
                changes.insert(key.clone(), json!([old_json.get(&key), value]));
            }
            map.insert(key, value);
        }
    }
    communities::admin::set_settings(ctx.tx, c, &Value::Object(map).to_string())?;
    // SPEC: §9.2 gives no audience; every admitted member (the actor included, for its other
    // devices). Pending and suspended members re-read the profile with `community.get`.
    ctx.emit_member(
        &Audience::Admitted { except: None },
        &Event::CommunityUpdated(new),
    )?;
    ctx.audit(
        "community.update",
        ("community", None),
        None,
        None,
        &Value::Object(changes),
    )?;
    Ok(())
}

/// The profile as the audit log names it: pictures by their hash.
fn audited(p: &CommunityProfile) -> Result<Value, ServiceError> {
    let mut v = serde_json::to_value(p)?;
    if let Value::Object(fields) = &mut v {
        for key in ["icon", "banner"] {
            if let Some(hash) = fields.get(key).and_then(|x| x.get("hash")).cloned() {
                fields.insert(key.into(), hash);
            }
        }
    }
    Ok(v)
}
