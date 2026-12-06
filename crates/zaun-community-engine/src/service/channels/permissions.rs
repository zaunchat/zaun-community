//! `channel.permissions.update` (specification §8.2, permissions §2.2, §2.4, §4.4).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::channel::PermissionsUpdate;
use zaun_community_protocol::command::object as wire;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::limits::OVERRIDES_PER_CHANNEL;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::overrides::{
    OverrideWrite, override_edit, validate_override,
};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

use crate::repo::channels;
use crate::service::channels::shared::{announce, audit, object, reload, target};
use crate::service::channels::sync;
use crate::service::channels::visibility::{Viewers, settle};
use crate::service::common::views;
use crate::service::{ChannelView, Ctx, Handled, ServiceError, ok};

/// `channel.permissions.update`: `VIEW_CHANNEL` + `MANAGE_ROLES` in the channel; each edit is
/// validated (§2.2) and checked against the hierarchy and the actor's bits in the channel
/// (§4.4). On a synced channel the parent's overrides are copied, edited, and the channel
/// stops syncing (§2.4). Visibility changes (also of a category's synced children),
/// `channel.updated` and an audit entry follow.
///
/// # Errors
/// `NOT_FOUND` (channel or target), `FORBIDDEN`, `BAD_REQUEST{set}`,
/// `CONFLICT{limit_reached}`, `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &PermissionsUpdate) -> Handled {
    let view = target(ctx, body.channel_id)?;
    let chp = ctx
        .require(Some(&view), false, Permissions::empty())?
        .effective;
    let (c, ch) = (ctx.community()?, view.id());
    let mut work = sync::effective(&view);
    for w in &body.set {
        let o = views::stored_override(w);
        let old = value(&work, &o.target);
        let write = validate_override(old, o.allow, o.deny)
            .map_err(|_| ErrorBody::bad_request(Some("set")))?;
        edit(
            ctx,
            chp,
            &o.target,
            old.unwrap_or_default(),
            (o.allow, o.deny),
        )?;
        work.retain(|x| x.target != o.target);
        if write == OverrideWrite::Store {
            work.push(o);
        }
    }
    for t in &body.remove {
        let t = stored_target(t);
        let Some(old) = value(&work, &t) else {
            continue;
        };
        edit(ctx, chp, &t, old, Default::default())?;
        work.retain(|x| x.target != t);
    }
    if work.len() > OVERRIDES_PER_CHANNEL {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let mut family = vec![ch];
    if view.rec.kind == ChannelKind::Category {
        let children = ChannelView::all(ctx.tx, c)?.into_iter();
        family.extend(
            children
                .filter(|v| v.rec.parent_id == Some(ch))
                .map(|v| v.id()),
        );
    }
    let before = Viewers::capture(ctx.tx, c, &family, ctx.now_ms)?;
    sync::store_overrides(ctx, &view, &work)?;
    if view.rec.sync_with_parent {
        let mut rec = view.rec.clone();
        rec.sync_with_parent = false;
        channels::admin::update(ctx.tx, c, &rec)?;
    }
    let diff = settle(ctx, &before)?;
    let new = object(&reload(ctx, ch)?);
    let kept = diff.get(&ch).map(|d| d.kept.clone()).unwrap_or_default();
    announce(ctx, &new, kept)?;
    let old_list: Vec<_> = view.overrides.iter().map(views::wire_override).collect();
    let changes = json!({
        "overrides": [old_list, new.overrides],
        "sync_with_parent": [view.rec.sync_with_parent, new.sync_with_parent],
    });
    audit(ctx, "channel.permissions_update", ch, &changes)?;
    ok(&new)
}

/// The `(allow, deny)` stored for `target`, if any.
fn value(list: &[Override], target: &OverrideTarget) -> Option<(Permissions, Permissions)> {
    list.iter()
        .find(|o| o.target == *target)
        .map(|o| (o.allow, o.deny))
}

/// A wire override target as stored.
fn stored_target(t: &wire::OverrideTarget) -> OverrideTarget {
    match t {
        wire::OverrideTarget::Role(r) => OverrideTarget::Role(*r),
        wire::OverrideTarget::Member(m) => OverrideTarget::Member(*m),
    }
}

/// One override edit: the target must exist; hierarchy and held bits (§4.4).
fn edit(
    ctx: &Ctx<'_>,
    chp: Permissions,
    target: &OverrideTarget,
    old: (Permissions, Permissions),
    new: (Permissions, Permissions),
) -> Result<(), ServiceError> {
    let subject = sync::subject(ctx, target)?.ok_or_else(ErrorBody::not_found)?;
    override_edit(&ctx.party()?, chp, subject, old, new).map_err(|r| ctx.refuse(&r))
}
