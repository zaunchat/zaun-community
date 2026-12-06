//! `sync.resume` (specification §10.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{ChannelFloor, ChannelHead, Resync, Stream};
use zaun_community_protocol::command::sync::{ChannelEvents, EventsPage, Resume, Resumed};
use zaun_community_protocol::limits::{PAGE_BYTES, RESUME_EVENTS_PER_STREAM};

use crate::repo::counters;
use crate::service::channels::history::Window;
use crate::service::common::budget::{Budget, json_len};
use crate::service::sync::events::{Start, channel_read, channel_start, member_read, member_start};
use crate::service::{ChannelView, Ctx, Handled, ServiceError, ok};

/// `sync.resume`: up to 50 events per stream, hidden and new channels, floors (§10.3), within
/// `PAGE_BYTES`. Lifts a flow-control stall.
///
/// Two passes: the first builds everything but the events (no event is read), so the second
/// knows what the events have left of `PAGE_BYTES`. Events then go in stream order (member,
/// then the listed channels) while they fit, none forced in; from the first stream cut short
/// on, nothing more is read. A stream cut short, possibly to no events, has `has_more` when
/// it holds anything after its start, and the client continues it with `sync.events` (whose
/// page always holds an event).
///
/// # Errors
/// `INTERNAL`.
pub fn resume(ctx: &mut Ctx<'_>, body: &Resume) -> Handled {
    let actor = ctx.actor()?.clone();
    let mut out = Resumed {
        member: None,
        channels: Vec::new(),
        resync: Vec::new(),
        hidden: Vec::new(),
        new: Vec::new(),
        floors: Vec::new(),
        chain_heads: Vec::new(),
    };
    let member = member_start(ctx, &actor, body.member_after)?;
    match member {
        Some(_) => {
            out.member = Some(EventsPage {
                events: Vec::new(),
                has_more: false,
                floor: None,
            });
        }
        None => out.resync.push(Resync {
            stream: Stream::Member,
            channel_id: None,
        }),
    }
    let all = ChannelView::all_for(ctx.tx, &actor)?;
    let mut starts: Vec<Start> = Vec::new();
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
        let (start, floor) = channel_start(ctx, &actor, view, listed.after)?;
        out.floors.push(ChannelFloor {
            channel_id: view.id(),
            floor,
        });
        match start {
            Some(start) => {
                out.channels.push(ChannelEvents {
                    channel_id: view.id(),
                    events: Vec::new(),
                    has_more: false,
                });
                starts.push(start);
            }
            None => out.resync.push(Resync {
                stream: Stream::Channel,
                channel_id: Some(view.id()),
            }),
        }
    }
    for view in all.iter().filter(|v| v.visible_to(&actor, ctx.now_ms)) {
        if body.channels.iter().any(|l| l.channel_id == view.id()) {
            continue;
        }
        let window = Window::load(ctx.tx, &actor, view)?;
        let head = window.head;
        // Without `READ_MESSAGE_HISTORY` nothing below the head is readable: saying so here
        // spares the client a request that could only return the floor.
        let floor = if ctx.chp(view)?.has(Permissions::READ_MESSAGE_HISTORY) {
            window.stream_floor(ctx.tx, &actor, view)?
        } else {
            head
        };
        out.new.push(ChannelHead {
            channel_id: view.id(),
            head_seq: head,
            floor,
        });
    }
    fill(ctx, &actor, &mut out, member, &starts)?;
    ctx.changes.resynced = true;
    ok(&out)
}

/// The second pass: reads each stream's events into `out` within what the rest leaves of
/// `PAGE_BYTES` (`has_more: false`, the longer, is what was measured).
fn fill(
    ctx: &Ctx<'_>,
    actor: &crate::service::Actor,
    out: &mut Resumed,
    member: Option<Start>,
    starts: &[Start],
) -> Result<(), ServiceError> {
    let limit = RESUME_EVENTS_PER_STREAM;
    let mut budget = Budget::strict(PAGE_BYTES.saturating_sub(json_len(&*out)));
    let mut spent = false;
    if let (Some(page), Some(start)) = (out.member.as_mut(), member) {
        (page.events, page.has_more) = member_read(ctx, actor, start, limit, &mut budget)?;
        spent = cut(page.events.len(), limit, page.has_more);
    }
    for (channel, start) in out.channels.iter_mut().zip(starts) {
        if spent {
            channel.has_more = start.pending();
            continue;
        }
        let ch = channel.channel_id;
        (channel.events, channel.has_more) =
            channel_read(ctx, actor, ch, *start, limit, &mut budget)?;
        spent = cut(channel.events.len(), limit, channel.has_more);
    }
    Ok(())
}

/// Whether a stream stopped for the budget rather than at its end or its 50 events.
const fn cut(taken: usize, limit: usize, has_more: bool) -> bool {
    has_more && taken < limit
}
