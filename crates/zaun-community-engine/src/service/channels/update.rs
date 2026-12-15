//! `channel.update` (specification §8.2, permissions §2.4, §4.4, ADR-0014).

use zaun_community_protocol::command::channel::Update;
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::model::{ChannelKind, HistoryAccess};
use zaun_community_protocol::permissions::Resolved;

use crate::prelude::*;
use crate::repo::channels::ChannelRecord;
use crate::repo::{channels, counters, delivery, overrides};
use crate::service::channels::shared::{announce, audit, changes, object, reload, target};
use crate::service::channels::sync;
use crate::service::channels::visibility::{Viewers, settle};

/// `channel.update`: `VIEW_CHANNEL` + `MANAGE_CHANNELS` in the channel; a new parent must be
/// a category where the actor has `MANAGE_CHANNELS`; `sync_with_parent: true` follows §2.4;
/// slowmode is raised to an active lockdown's minimum; a history change adds a policy
/// revision; `user_limit` and `bitrate` are for voice channels only. Visibility changes,
/// `channel.updated` (which tells a voice channel's participants its new bitrate) and an
/// audit entry follow.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST{parent_id|sync_with_parent|user_limit|bitrate}`,
/// `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let view = target(ctx, body.channel_id)?;
    let chp = ctx.require(Some(&view), false, Permissions::empty())?;
    let (c, ch) = (ctx.community()?, view.id());
    // SPEC: `public_distribution: true` is refused by validation (Appendix A is not v1);
    // `false` changes nothing in v1 but is still owner-only.
    if !body.public_distribution.is_keep() && !ctx.actor()?.is_owner {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    let mut rec = view.rec.clone();
    if let Patch::Set(name) = &body.name {
        rec.name.clone_from(name);
    }
    match &body.topic {
        Patch::Keep => {}
        Patch::Clear => rec.topic = None,
        Patch::Set(t) => rec.topic = Some(t.clone()),
    }
    if let Patch::Set(s) = body.slowmode_s {
        rec.slowmode_s = s.max(ctx.actor()?.forced_slowmode_s);
    }
    if let Patch::Set(locked) = body.locked {
        rec.locked = locked;
    }
    if let Patch::Set(typing) = body.typing {
        rec.typing = typing;
    }
    if !body.user_limit.is_keep() && rec.kind != ChannelKind::Voice {
        return Err(ErrorBody::bad_request(Some("user_limit")).into());
    }
    match body.user_limit {
        Patch::Keep => {}
        Patch::Clear => rec.user_limit = None,
        Patch::Set(n) => rec.user_limit = Some(n),
    }
    if !body.bitrate.is_keep() && rec.kind != ChannelKind::Voice {
        return Err(ErrorBody::bad_request(Some("bitrate")).into());
    }
    match body.bitrate {
        Patch::Keep => {}
        Patch::Clear => rec.bitrate = None,
        Patch::Set(bps) => rec.bitrate = Some(bps),
    }
    if let Patch::Set(r) = body.retention {
        rec.retention_s = r.max_age_s;
        rec.retention_count = r.max_count;
    }
    rec.parent_id = new_parent(ctx, &view, &body.parent_id)?;
    // Only a new parent or a `sync_with_parent` edit can change who views the channel
    // (`locked` removes sending bits, never VIEW_CHANNEL).
    let may_change = rec.parent_id != view.rec.parent_id || !body.sync_with_parent.is_keep();
    let before = may_change
        .then(|| Viewers::capture(ctx.tx, c, &[ch], ctx.now_ms))
        .transpose()?;
    set_sync(ctx, &view, &mut rec, body.sync_with_parent.clone(), &chp)?;
    if let Patch::Set(h) = body.history
        && h != rec.history
    {
        // An encrypted channel's history is fixed: a member added later cannot read
        // earlier messages anyway (ADR-0023).
        if rec.encrypted {
            return Err(ErrorBody::bad_request(Some("history")).into());
        }
        set_history(ctx, &mut rec, h)?;
    }
    channels::admin::update(ctx.tx, c, &rec)?;
    let diff = match &before {
        Some(before) => settle(ctx, before)?,
        None => Viewers::capture(ctx.tx, c, &[ch], ctx.now_ms)?.unchanged(),
    };
    let now = reload(ctx, ch)?;
    let new = object(&now);
    let kept = diff.get(&ch).map(|d| d.kept.clone()).unwrap_or_default();
    announce(ctx, &new, kept)?;
    audit(ctx, "channel.update", ch, &changes(&object(&view), &new)?)?;
    ok(&new)
}

/// The parent after the update: a category the actor can view and manage, or none.
fn new_parent(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    patch: &Patch<ChannelId>,
) -> Result<Option<ChannelId>, ServiceError> {
    let bad = || ServiceError::from(ErrorBody::bad_request(Some("parent_id")));
    match patch {
        Patch::Keep => Ok(view.rec.parent_id),
        Patch::Clear => Ok(None),
        Patch::Set(p) if view.rec.parent_id == Some(*p) => Ok(Some(*p)),
        Patch::Set(p) => {
            if view.rec.kind == ChannelKind::Category || *p == view.id() {
                return Err(bad());
            }
            let parent = ctx.visible_channel(*p)?;
            if parent.rec.kind != ChannelKind::Category {
                return Err(bad());
            }
            ctx.chp(&parent)?
                .require(Permissions::MANAGE_CHANNELS)
                .map_err(|d| ctx.deny(&d))?;
            Ok(Some(*p))
        }
    }
}

/// `sync_with_parent` after the update. Unless the body sets it, a channel that changes
/// parent is detached with copies of its effective overrides.
// SPEC: §2.4 does not say what moving a synced channel does; detaching keeps every
// member's access unchanged, and re-syncing to the new parent is an explicit, checked edit.
fn set_sync(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    rec: &mut ChannelRecord,
    patch: Patch<bool>,
    chp: &Resolved,
) -> Result<(), ServiceError> {
    let was = sync::synced(view);
    let same_parent = rec.parent_id == view.rec.parent_id;
    let want = match patch {
        Patch::Set(v) => v,
        Patch::Keep | Patch::Clear => was && same_parent,
    };
    if !want {
        sync::detach(ctx, view)?;
        rec.sync_with_parent = false;
        return Ok(());
    }
    let Some(parent) = rec.parent_id.filter(|_| rec.kind != ChannelKind::Category) else {
        return Err(ErrorBody::bad_request(Some("sync_with_parent")).into());
    };
    if !(was && same_parent) {
        let adopted = overrides::list(ctx.tx, ctx.community()?, parent)?;
        sync::check_adopt(ctx, view, chp, &adopted)?;
    }
    rec.sync_with_parent = true;
    Ok(())
}

/// A new history policy: the next `history_rev` and its `channel_history_policies` row.
/// Switching to `since_joined` or `none` also raises floors to each member's access time,
/// so the stricter current policy hides what preceded it (§10.6); floors never go down.
fn set_history(
    ctx: &Ctx<'_>,
    rec: &mut ChannelRecord,
    h: HistoryAccess,
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let leaving_none = rec.history == HistoryAccess::None;
    rec.history = h;
    rec.history_rev = rec.history_rev.saturating_add(1);
    channels::admin::add_policy(ctx.tx, c, rec.channel_id, (rec.history_rev, h), ctx.now_ms)?;
    if matches!(h, HistoryAccess::SinceJoined | HistoryAccess::None) {
        channels::admin::raise_floors_to_access(ctx.tx, c, rec.channel_id)?;
    }
    if leaving_none {
        // What was posted under `none` was live-only; the stricter stamp keeps it out of
        // history after the change (§10.6).
        let head = counters::channel(ctx.tx, c, rec.channel_id)?.head;
        delivery::raise_access(ctx.tx, c, rec.channel_id, head)?;
    }
    Ok(())
}
