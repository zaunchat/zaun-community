//! `channel.reorder` (specification §8.2, §9.2, permissions §4.4).

use std::collections::BTreeMap;

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::channel::Reorder;
use zaun_community_protocol::command::object::{ChannelPosition, Empty};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{ChannelsReordered, Event};
use zaun_community_protocol::ids::MemberId;
use zaun_community_protocol::model::ChannelKind;

use crate::repo::channels;
use crate::repo::channels::ChannelRecord;
use crate::service::channels::shared::audit;
use crate::service::channels::sync;
use crate::service::channels::visibility::{Change, Viewers, settle};
use crate::service::{Audience, ChannelView, Ctx, Handled, ServiceError, ok};

/// `channel.reorder`: `VIEW_CHANNEL` on every listed channel (else `NOT_FOUND`), and
/// `VIEW_CHANNEL` + `MANAGE_CHANNELS` on each one whose position or parent changes (and in
/// a new parent category). A moved synced channel is detached with copies of its effective
/// overrides. Each admitted member gets `channel.reordered` with the entries it can see.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST{positions}`, `INTERNAL`.
pub(crate) fn reorder(ctx: &mut Ctx<'_>, body: &Reorder) -> Handled {
    let c = ctx.community()?;
    let mut moved = Vec::new();
    for p in &body.positions {
        let view = crate::service::channels::shared::not_dm(ctx.visible_channel(p.channel_id)?)?;
        if view.rec.position == p.position && view.rec.parent_id == p.parent_id {
            continue;
        }
        ctx.require(Some(&view), false, Permissions::empty())?;
        let rec = moved_record(ctx, &view, p)?;
        moved.push((view, rec));
    }
    if moved.is_empty() {
        return ok(&Empty {});
    }
    let listed: Vec<_> = body.positions.iter().map(|p| p.channel_id).collect();
    // A new position alone changes nobody's view; a new parent may.
    let reparented = moved
        .iter()
        .any(|(view, rec)| rec.parent_id != view.rec.parent_id);
    let before = reparented
        .then(|| Viewers::capture(ctx.tx, c, &listed, ctx.now_ms))
        .transpose()?;
    for (view, rec) in &moved {
        if rec.parent_id != view.rec.parent_id {
            sync::detach(ctx, view)?;
        }
        channels::admin::update(ctx.tx, c, rec)?;
    }
    let diff = match &before {
        Some(before) => settle(ctx, before)?,
        None => Viewers::capture(ctx.tx, c, &listed, ctx.now_ms)?.unchanged(),
    };
    notify(ctx, &body.positions, &diff)?;
    // SPEC: §8.8 lists no `channel.reorder` action; each moved channel is recorded as a
    // `channel.update` of its position and parent, so hidden channels stay filterable.
    for (view, rec) in &moved {
        let changes = json!({
            "position": [view.rec.position, rec.position],
            "parent_id": [view.rec.parent_id, rec.parent_id],
        });
        audit(ctx, "channel.update", rec.channel_id, &changes)?;
    }
    ok(&Empty {})
}

/// The row after the move; a new parent must be a category the actor can view and manage.
fn moved_record(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    p: &ChannelPosition,
) -> Result<ChannelRecord, ServiceError> {
    let mut rec = view.rec.clone();
    rec.position = p.position;
    if p.parent_id != view.rec.parent_id {
        if let Some(parent) = p.parent_id {
            let bad = || ServiceError::from(ErrorBody::bad_request(Some("positions")));
            if view.rec.kind == ChannelKind::Category {
                return Err(bad());
            }
            let pv = ctx.visible_channel(parent)?;
            if pv.rec.kind != ChannelKind::Category {
                return Err(bad());
            }
            ctx.chp(&pv)?
                .require(Permissions::MANAGE_CHANNELS)
                .map_err(|d| ctx.deny(&d))?;
        }
        rec.parent_id = p.parent_id;
        rec.sync_with_parent = false;
    }
    Ok(rec)
}

/// `channel.reordered` with only the entries each member can now see (§9.2): members who
/// see the same entries share one event.
fn notify(
    ctx: &mut Ctx<'_>,
    positions: &[ChannelPosition],
    diff: &BTreeMap<zaun_community_protocol::ids::ChannelId, Change>,
) -> Result<(), ServiceError> {
    let mut seen: BTreeMap<MemberId, Vec<usize>> = BTreeMap::new();
    for (i, p) in positions.iter().enumerate() {
        for m in diff
            .get(&p.channel_id)
            .map(Change::viewers)
            .unwrap_or_default()
        {
            seen.entry(m).or_default().push(i);
        }
    }
    let mut groups: BTreeMap<Vec<usize>, Vec<MemberId>> = BTreeMap::new();
    for (m, entries) in seen {
        groups.entry(entries).or_default().push(m);
    }
    for (entries, members) in groups {
        let event = Event::ChannelReordered(ChannelsReordered {
            positions: entries
                .iter()
                .filter_map(|i| positions.get(*i).cloned())
                .collect(),
        });
        ctx.emit_member(&Audience::Members(members), &event)?;
    }
    Ok(())
}
