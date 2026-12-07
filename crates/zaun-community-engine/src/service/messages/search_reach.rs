//! The reach of one `message.search` (specification §8.5, §10.6, §8.13, §8.15): the channels
//! the member may read now (`VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`, its own DMs only) and,
//! in each, one [`Bound`] per history policy revision: above the member's floor, above what
//! that stamped revision and the current policy hide, above retention's `max_count` edge and
//! no older than its `max_age_s`. A revision without a bound matches nothing (fail closed).

use std::collections::HashMap;

use zaun_community_protocol::model::ChannelKind;

use crate::prelude::*;
use crate::repo::search::bounds::{self, Bound};
use crate::service::channels::history::Window;

/// `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`: what `message.history` needs in a channel.
const READ: Permissions = Permissions::VIEW_CHANNEL.union(Permissions::READ_MESSAGE_HISTORY);

/// Where one search may read.
#[derive(Debug)]
pub(super) struct Reach {
    /// The bounds the query joins on.
    pub bounds: Vec<Bound>,
    /// The channels searched, for reading each hit's neighbours.
    pub views: HashMap<ChannelId, ChannelView>,
    /// The member is a bot without `message_content` (§8.13).
    pub strip: bool,
}

/// The reach of `actor`'s search over `listed` channels, or over every channel it may read
/// when none is listed.
///
/// # Errors
/// `NOT_FOUND` for a listed channel the member cannot view (or that does not exist, or a DM
/// of others: indistinguishable, §11); `FORBIDDEN` for one it views without
/// `READ_MESSAGE_HISTORY`; `INTERNAL`.
pub(super) fn reach(
    ctx: &Ctx<'_>,
    actor: &Actor,
    listed: &[ChannelId],
) -> Result<Reach, ServiceError> {
    let strip = actor.member.bot_id.is_some()
        && crate::distrib::strip::needs_stripping(ctx.tx, actor.community, actor.id())?;
    let views = if listed.is_empty() {
        readable(ctx, actor)?
    } else {
        let mut out = Vec::with_capacity(listed.len());
        for ch in listed {
            let view = ctx.visible_channel(*ch)?;
            ctx.chp(&view)?.require(READ).map_err(|d| ctx.deny(&d))?;
            out.push(view);
        }
        out
    };
    let mut bounds = Vec::new();
    for view in &views {
        bounds.extend(channel_bounds(ctx, actor, view, strip)?);
    }
    let views = views.into_iter().map(|v| (v.id(), v)).collect();
    Ok(Reach {
        bounds,
        views,
        strip,
    })
}

/// Every channel of the community and every DM of the member that it may read now.
fn readable(ctx: &Ctx<'_>, actor: &Actor) -> Result<Vec<ChannelView>, ServiceError> {
    let mut all = ChannelView::all(ctx.tx, actor.community)?;
    for ch in bounds::dms_of(ctx.tx, actor.community, actor.id())? {
        all.extend(ChannelView::load(ctx.tx, actor.community, ch)?);
    }
    let mut out = Vec::with_capacity(all.len());
    for view in all {
        if view.rec.kind != ChannelKind::Category
            && !view.hides_from(actor.id())
            && ctx.chp(&view)?.has(READ)
        {
            out.push(view);
        }
    }
    Ok(out)
}

/// One bound per history policy revision of `view`'s channel.
fn channel_bounds(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    strip: bool,
) -> Result<Vec<Bound>, ServiceError> {
    let (c, ch) = (actor.community, view.id());
    let window = Window::load(ctx.tx, actor, view)?;
    let mut base = window.floor();
    if let Some(keep) = view.rec.retention_count
        && let Some(edge) = bounds::count_edge(ctx.tx, c, ch, keep)?
    {
        base = base.max(edge);
    }
    let since = view
        .rec
        .retention_s
        .map_or(0, |s| ctx.now_ms.saturating_sub(s.saturating_mul(1_000)));
    // A DM to a bot is always whole, whatever its `message_content` grant (§8.15).
    let whole = !strip || view.dm.is_some();
    Ok(bounds::revisions(ctx.tx, c, ch)?
        .into_iter()
        .map(|(rev, policy)| Bound {
            channel: ch,
            rev,
            low: base.max(window.hidden_by(policy)),
            since,
            whole,
        })
        .collect())
}
