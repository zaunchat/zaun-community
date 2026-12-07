//! `community.update` (specification §8.1, permissions §5): the host-managed profile only.

use serde_json::{Map, Value, json};
use zaun_community_protocol::command::community::{ProfileResponse, Update};
use zaun_community_protocol::command::object::CommunityProfile;
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::model::ChannelKind;

use crate::prelude::*;
use crate::repo::communities;
use crate::service::common::views;
use crate::service::community::checks::operated;

/// `community.update`: `MANAGE_COMMUNITY`; `system_channel_id` must name a non-category
/// channel the actor can view (`null` clears it); only the owner changes `review_failure`.
/// Emits `community.updated` and audits.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND` (channel), `BAD_REQUEST{system_channel_id}` (a category),
/// `HOST_NOT_AUTHORIZED`, `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let (c, rec) = operated(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let old = views::profile(&rec);
    let mut new = old;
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
    save(ctx, c, &rec.settings, old, new)?;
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
    let old = views::profile(&rec);
    if old.system_channel_id != Some(ch) {
        return Ok(());
    }
    let new = CommunityProfile {
        system_channel_id: None,
        ..old
    };
    save(ctx, c, &rec.settings, old, new)
}

/// Writes the profile into `settings` (keeping any other key), tells the admitted members
/// and audits the changed fields.
fn save(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    settings: &str,
    old: CommunityProfile,
    new: CommunityProfile,
) -> Result<(), ServiceError> {
    let mut map: Map<String, Value> = serde_json::from_str(settings).unwrap_or_default();
    let (old_json, new_json) = (serde_json::to_value(old)?, serde_json::to_value(new)?);
    let mut changes = Map::new();
    if let Value::Object(fields) = &new_json {
        for (key, value) in fields {
            if old_json.get(key) != Some(value) {
                changes.insert(key.clone(), json!([old_json.get(key), value]));
            }
            map.insert(key.clone(), value.clone());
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
