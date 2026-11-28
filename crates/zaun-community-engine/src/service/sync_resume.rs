//! `sync.resume` (specification §10.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{ChannelFloor, ChannelHead, Resync, Stream};
use zaun_community_protocol::command::sync::{ChannelEvents, EventsPage, Resume, Resumed};
use zaun_community_protocol::limits::RESUME_EVENTS_PER_STREAM;

use super::chan::floor_of;
use super::message_history::policy_low;
use super::sync_read::{channel_page, member_page};
use super::{ChannelView, Ctx, Handled, ok};
use crate::repo::counters;

/// `sync.resume`: up to 50 events per stream, hidden and new channels, floors (§10.3). Lifts
/// a flow-control stall.
///
/// # Errors
/// `INTERNAL`.
pub fn resume(ctx: &mut Ctx<'_>, body: &Resume) -> Handled {
    let actor = ctx.actor()?.clone();
    let limit = RESUME_EVENTS_PER_STREAM;
    let mut out = Resumed {
        member: None,
        channels: Vec::new(),
        resync: Vec::new(),
        hidden: Vec::new(),
        new: Vec::new(),
        floors: Vec::new(),
        chain_heads: Vec::new(),
    };
    match member_page(ctx, &actor, body.member_after, limit)? {
        Some((events, has_more)) => {
            out.member = Some(EventsPage {
                events,
                has_more,
                floor: None,
            })
        }
        None => out.resync.push(Resync {
            stream: Stream::Member,
            channel_id: None,
        }),
    }
    let all = ChannelView::all(ctx.tx, actor.community)?;
    for listed in &body.channels {
        let view = all.iter().find(|v| v.id() == listed.channel_id);
        let Some(view) = view.filter(|v| v.visible_to(&actor, ctx.now_ms)) else {
            out.hidden.push(listed.channel_id);
            continue;
        };
        if !ctx.chp(view)?.has(Permissions::READ_MESSAGE_HISTORY) {
            // Live delivery only: nothing below the head is readable (§10.2).
            let head = counters::channel(ctx.tx, actor.community, view.id())?.head;
            out.floors.push(ChannelFloor {
                channel_id: view.id(),
                floor: head,
            });
            continue;
        }
        let (page, floor) = channel_page(ctx, &actor, view, listed.after, limit)?;
        out.floors.push(ChannelFloor {
            channel_id: view.id(),
            floor,
        });
        match page {
            Some((events, has_more)) => out.channels.push(ChannelEvents {
                channel_id: view.id(),
                events,
                has_more,
            }),
            None => out.resync.push(Resync {
                stream: Stream::Channel,
                channel_id: Some(view.id()),
            }),
        }
    }
    for view in all.iter().filter(|v| v.visible_to(&actor, ctx.now_ms)) {
        if !body.channels.iter().any(|l| l.channel_id == view.id()) {
            let head = counters::channel(ctx.tx, actor.community, view.id())?.head;
            let floor =
                floor_of(ctx.tx, &actor, view.id())?.max(policy_low(view.rec.history, head));
            out.new.push(ChannelHead {
                channel_id: view.id(),
                head_seq: head,
                floor,
            });
        }
    }
    ctx.changes.resynced = true;
    ok(&out)
}
