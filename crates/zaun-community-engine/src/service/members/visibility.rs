//! Visibility changes (specification §9.3): which channels members see before and after a
//! change of roles or permissions, with floors for gained channels and `channel.created` /
//! `channel.deleted` (`access_gained` / `access_lost`) on their member streams.

use rusqlite::Connection;
use zaun_community_protocol::event::{ChannelCreated, ChannelDeleted, VisibilityReason};

use crate::prelude::*;
use crate::repo::{counters, delivery};
use crate::service::channels::view::initial_floor_seq;
use crate::service::common::views;

/// The channels each member could view before the change.
#[derive(Debug, Clone, Default)]
pub struct Before(Vec<(MemberId, Vec<ChannelId>)>);

/// The channels `m` can view now; none unless admitted.
fn visible(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<Vec<ChannelId>> {
    let Some(actor) = Actor::load(conn, c, m, now)? else {
        return Ok(Vec::new());
    };
    if !actor.state().is_admitted() {
        return Ok(Vec::new());
    }
    Ok(ChannelView::all(conn, c)?
        .into_iter()
        .filter(|v| v.visible_to(&actor, now))
        .map(|v| v.id())
        .collect())
}

/// Records what `members` see now, before a change.
///
/// # Errors
/// SQLite errors.
pub fn before(ctx: &Ctx<'_>, members: &[MemberId]) -> Result<Before, ServiceError> {
    let c = ctx.community()?;
    let mut out = Vec::new();
    for m in members {
        out.push((*m, visible(ctx.tx, c, *m, ctx.now_ms)?));
    }
    Ok(Before(out))
}

/// After the change: floors for gained channels and the §9.3 events, per member.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn apply(ctx: &mut Ctx<'_>, before: Before) -> Result<(), ServiceError> {
    let (c, now) = (ctx.community()?, ctx.now_ms);
    let mut changed = std::collections::BTreeSet::new();
    for (m, old) in before.0 {
        let new = visible(ctx.tx, c, m, now)?;
        changed.extend(new.iter().filter(|ch| !old.contains(ch)).copied());
        changed.extend(old.iter().filter(|ch| !new.contains(ch)).copied());
        let to = Audience::Members(vec![m]);
        for ch in new.iter().filter(|ch| !old.contains(ch)) {
            let Some(view) = ChannelView::load(ctx.tx, c, *ch)? else {
                continue;
            };
            let head = counters::channel(ctx.tx, c, *ch)?.head;
            delivery::set_floor(
                ctx.tx,
                c,
                m,
                *ch,
                initial_floor_seq(view.rec.history, head),
                head,
                now,
            )?;
            let event = Event::ChannelCreated(Box::new(ChannelCreated {
                channel: views::channel(&view, None),
                reason: Some(VisibilityReason::AccessGained),
            }));
            ctx.emit_member(&to, &event)?;
        }
        for ch in old.iter().filter(|ch| !new.contains(ch)) {
            let event = Event::ChannelDeleted(ChannelDeleted {
                channel_id: *ch,
                reason: Some(VisibilityReason::AccessLost),
            });
            ctx.emit_member(&to, &event)?;
        }
    }
    // Encrypted channels whose viewers changed: their groups must add or remove (§8.18).
    crate::service::e2ee::announce_channels(ctx, c, changed)?;
    Ok(())
}

/// `channel.updated` to the viewers of each channel whose overrides changed.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn channels_updated(ctx: &mut Ctx<'_>, channels: &[ChannelId]) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    for ch in channels {
        if let Some(view) = ChannelView::load(ctx.tx, c, *ch)? {
            let event = Event::ChannelUpdated(Box::new(views::channel(&view, None)));
            ctx.emit_member(&Audience::ChannelViewers(*ch), &event)?;
        }
    }
    Ok(())
}
