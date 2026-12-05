//! `sync.events` and `sync.resume` (specification §10.2, §10.3, §10.6). Visibility is
//! re-checked on every request (§10.4).

use serde_json::value::RawValue;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Stream;
use zaun_community_protocol::command::sync::{Events, EventsPage};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::PAGE_BYTES;

use super::budget::{Budget, json_len};
use super::history_rule::Window;
use super::moderation::lock_query::expensive_cut;
use super::{Actor, ChannelView, Ctx, Handled, ServiceError, ok, render_event};
use crate::distrib::strip::{for_bot, needs_stripping};
use crate::repo::events::StreamEvent;
use crate::repo::{counters, events};

/// A page, or `None` when the cursor is older than the retained range (`RESYNC_REQUIRED`).
type Page = Option<(Vec<Box<RawValue>>, bool)>;

/// The page's events as `actor` may read them: a bot without `message_content` gets message
/// events without content, as live (§8.13).
fn rendered(
    ctx: &Ctx<'_>,
    actor: &Actor,
    rows: Vec<StreamEvent>,
    limit: usize,
) -> Result<(Vec<Box<RawValue>>, bool), ServiceError> {
    let strip = needs_stripping(ctx.tx, actor.community, actor.id())?;
    let more = rows.len() > limit;
    let mut out = Vec::with_capacity(rows.len().min(limit));
    for row in rows.into_iter().take(limit) {
        let mut json = render_event(&row.payload, Some(row.seq))?;
        if strip {
            json = for_bot(ctx.tx, actor.community, actor.id(), &json)?;
        }
        out.push(RawValue::from_string(json)?);
    }
    Ok((out, more))
}

pub(super) fn member_page(
    ctx: &Ctx<'_>,
    actor: &Actor,
    after: u64,
    limit: usize,
) -> Result<Page, ServiceError> {
    let counter = counters::member(ctx.tx, actor.community, actor.id())?;
    if after.saturating_add(1) < counter.low {
        return Ok(None);
    }
    let rows = events::member_range(ctx.tx, actor.community, actor.id(), after, limit as u32 + 1)?;
    rendered(ctx, actor, rows, limit).map(Some)
}

/// The channel page above `max(after, floor)` and the floor reported with it (the stream
/// floor of `history_rule`, which also withholds history a policy change must not expose);
/// `None` also
/// when a lockdown's `restrict_expensive` hides the cursor's range from `actor`.
pub(super) fn channel_page(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    after: u64,
    limit: usize,
) -> Result<(Page, u64), ServiceError> {
    let counter = counters::channel(ctx.tx, actor.community, view.id())?;
    let floor = Window::load(ctx.tx, actor, view)?.stream_floor(ctx.tx, actor, view)?;
    let start = after.max(floor);
    if start.saturating_add(1) < counter.low {
        return Ok((None, floor));
    }
    // `restrict_expensive` (§8.10): the newest `EXPENSIVE_HISTORY_DEPTH` sequences are the
    // whole retained range for a restricted member; an older cursor resyncs, and the client
    // then pages `message.history`, which applies the same line.
    if expensive_cut(actor, counter.head, ctx.now_ms).is_some_and(|cut| start < cut) {
        return Ok((None, floor));
    }
    let rows = events::channel_range(ctx.tx, actor.community, view.id(), start, limit as u32 + 1)?;
    Ok((Some(rendered(ctx, actor, rows, limit)?), floor))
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
    let page = match body.stream {
        Stream::Member => {
            let (events, has_more) = member_page(ctx, &actor, body.after, limit)?
                .ok_or_else(ErrorBody::resync_required_member)?;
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
            let (page, floor) = channel_page(ctx, &actor, &view, body.after, limit)?;
            let (events, has_more) = page.ok_or_else(|| ErrorBody::resync_required_channel(ch))?;
            EventsPage {
                events,
                has_more,
                floor: Some(floor),
            }
        }
        Stream::Live => return Err(ErrorBody::bad_request(Some("stream")).into()),
    };
    let mut page = page;
    let mut events = std::mem::take(&mut page.events);
    let mut budget = Budget::new(PAGE_BYTES.saturating_sub(json_len(&page)));
    budget.trim(&mut events, &mut page.has_more);
    page.events = events;
    ok(&page)
}
