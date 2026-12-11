//! `sync.events` and `sync.resume` (specification §10.2, §10.3, §10.6). Visibility is
//! re-checked on every request (§10.4).

use serde_json::value::RawValue;
use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::command::sync::{Events, EventsPage};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::distrib::named;
use crate::distrib::strip::{for_bot, needs_stripping};
use crate::prelude::*;
use crate::repo::events::StreamEvent;
use crate::repo::{counters, events};
use crate::service::channels::history::Window;
use crate::service::common::budget::{Budget, json_len};
use crate::service::lockdown::query::expensive_cut;
use crate::service::render_event;

/// A stream's events and whether more follow.
type StreamPage = (Vec<Box<RawValue>>, bool);

/// Where a stream's page starts: after `after`, with the stream's head.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Start {
    after: u64,
    head: u64,
}

impl Start {
    /// Whether the stream holds anything after the start.
    pub(crate) const fn pending(self) -> bool {
        self.head > self.after
    }
}

/// The page's events as `actor` may read them, each rendered only while `budget` has room
/// for the ones before it: the page stops at the first that does not fit, with `has_more`.
/// A bot without `message_content` gets message events without content, as live (§8.13).
fn rendered(
    ctx: &Ctx<'_>,
    actor: &Actor,
    rows: Vec<StreamEvent>,
    limit: usize,
    budget: &mut Budget,
) -> Result<StreamPage, ServiceError> {
    let strip = needs_stripping(ctx.tx, actor.community, actor.id())?;
    let bot = actor.member.bot_id.is_some();
    let mut more = rows.len() > limit;
    let mut out = Vec::with_capacity(rows.len().min(limit));
    for row in rows.into_iter().take(limit) {
        let mut json = render_event(&row.payload, Some(row.seq))?;
        if strip {
            json = for_bot(ctx.tx, actor.community, actor.id(), &json)?;
        }
        if bot {
            let env: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
            if let Some(s) = named::load(ctx.tx, actor.community, &env, ctx.now_ms)? {
                json = named::with_member(&json, &s);
            }
        }
        if !budget.take(json.len()) {
            more = true;
            break;
        }
        out.push(RawValue::from_string(json)?);
    }
    Ok((out, more))
}

/// Where the member stream's page starts, or `None` when `after` is older than its retained
/// range, or ahead of its head (`RESYNC_REQUIRED`).
pub(crate) fn member_start(
    ctx: &Ctx<'_>,
    actor: &Actor,
    after: u64,
) -> Result<Option<Start>, ServiceError> {
    let counter = counters::member(ctx.tx, actor.community, actor.id())?;
    if after.saturating_add(1) < counter.low || ahead(after, counter.head) {
        return Ok(None);
    }
    Ok(Some(Start {
        after,
        head: counter.head,
    }))
}

/// Whether a client cursor is past what the stream ever held: it read that stream from
/// another incarnation of this database (a hand-copied restore, §6.3), and resyncs.
const fn ahead(after: u64, head: u64) -> bool {
    after > head
}

/// The member stream's events after `start`, at most `limit`, within `budget`.
pub(crate) fn member_read(
    ctx: &Ctx<'_>,
    actor: &Actor,
    start: Start,
    limit: usize,
    budget: &mut Budget,
) -> Result<StreamPage, ServiceError> {
    let rows = events::member_range(
        ctx.tx,
        actor.community,
        actor.id(),
        start.after,
        limit as u32 + 1,
    )?;
    rendered(ctx, actor, rows, limit, budget)
}

/// Where the channel page starts, above `max(after, floor)`, and the floor reported with it (the
/// stream floor of [`crate::service::channels::history`], which also withholds history a policy
/// change must not expose). The start is `None` when the cursor is older than the retained range or
/// ahead of the head, and when a lockdown's `restrict_expensive` hides the cursor's range from
/// `actor`.
pub(crate) fn channel_start(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    after: u64,
) -> Result<(Option<Start>, u64), ServiceError> {
    let counter = counters::channel(ctx.tx, actor.community, view.id())?;
    let floor = Window::load(ctx.tx, actor, view)?.stream_floor(ctx.tx, actor, view)?;
    let start = after.max(floor);
    if start.saturating_add(1) < counter.low || ahead(after, counter.head) {
        return Ok((None, floor));
    }
    // `restrict_expensive` (§8.10): the newest `EXPENSIVE_HISTORY_DEPTH` sequences are the
    // whole retained range for a restricted member; an older cursor resyncs, and the client
    // then pages `message.history`, which applies the same line.
    if expensive_cut(actor, counter.head, ctx.now_ms).is_some_and(|cut| start < cut) {
        return Ok((None, floor));
    }
    let start = Start {
        after: start,
        head: counter.head,
    };
    Ok((Some(start), floor))
}

/// The channel stream's events after `start`, at most `limit`, within `budget`.
pub(crate) fn channel_read(
    ctx: &Ctx<'_>,
    actor: &Actor,
    ch: ChannelId,
    start: Start,
    limit: usize,
    budget: &mut Budget,
) -> Result<StreamPage, ServiceError> {
    let rows = events::channel_range(ctx.tx, actor.community, ch, start.after, limit as u32 + 1)?;
    rendered(ctx, actor, rows, limit, budget)
}

/// `sync.events` for the member stream or one channel stream. The page stops before it
/// exceeds `PAGE_BYTES` (at least one event), with `has_more`.
///
/// # Errors
/// `BAD_REQUEST`, `NOT_FOUND` (also a channel the member cannot view), `FORBIDDEN` (no
/// `READ_MESSAGE_HISTORY` now),
/// `RESYNC_REQUIRED`, `INTERNAL`.
pub fn events(ctx: &mut Ctx<'_>, body: &Events) -> Handled {
    let actor = ctx.actor()?.clone();
    let limit = body.limit as usize;
    // What the page without events leaves of `PAGE_BYTES` (`has_more: false` is the longer);
    // the first event always goes.
    let room = |floor: Option<u64>| {
        Budget::new(PAGE_BYTES.saturating_sub(json_len(&EventsPage {
            events: Vec::new(),
            has_more: false,
            floor,
        })))
    };
    let page = match body.stream {
        Stream::Member => {
            let start = member_start(ctx, &actor, body.after)?
                .ok_or_else(ErrorBody::resync_required_member)?;
            let (events, has_more) = member_read(ctx, &actor, start, limit, &mut room(None))?;
            EventsPage {
                events,
                has_more,
                floor: None,
            }
        }
        Stream::Channel => {
            let ch = body
                .channel_id
                .or(ctx.envelope.channel_id)
                .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
            // A channel the member cannot view does not exist for it (§11, permissions §6).
            let view = ctx.visible_channel(ch)?;
            ctx.require(
                Some(&view),
                false,
                Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY,
            )?;
            let (start, floor) = channel_start(ctx, &actor, &view, body.after)?;
            let start = start.ok_or_else(|| ErrorBody::resync_required_channel(ch))?;
            let (events, has_more) =
                channel_read(ctx, &actor, ch, start, limit, &mut room(Some(floor)))?;
            EventsPage {
                events,
                has_more,
                floor: Some(floor),
            }
        }
        Stream::Live => return Err(ErrorBody::bad_request(Some("stream")).into()),
    };
    ok(&page)
}
