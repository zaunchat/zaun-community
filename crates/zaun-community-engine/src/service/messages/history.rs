//! `message.history` with history floors (specification §8.5, §10.6, ADR-0014).

use zaun_community_protocol::command::message::{Get, History, HistoryPage};
use zaun_community_protocol::command::object::Message;
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::repo::messages;
use crate::service::channels::history::Window;
use crate::service::common::budget::{Budget, json_len};
use crate::service::common::views;
use crate::service::lockdown::query::{expensive_cut, lockdown_denial};
use crate::service::messages::send::channel_of;

/// Whether `actor` may read live message `m` of `view`'s channel now under the history rules
/// of `message.history` (§10.6, [`crate::service::channels::history`]), and within a lockdown's
/// `restrict_expensive` window (§8.10). Every path that hands a member a message it names
/// (reactions, report evidence, attachments, interactions) uses this, so none reveals more
/// than `message.history` would. The caller has checked `VIEW_CHANNEL` +
/// `READ_MESSAGE_HISTORY`.
///
/// # Errors
/// SQLite errors.
pub fn readable(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    m: &messages::MessageRecord,
) -> Result<bool, ServiceError> {
    if m.content.is_none() {
        return Ok(false);
    }
    let window = Window::load(ctx.tx, actor, view)?;
    if expensive_cut(actor, window.head, ctx.now_ms).is_some_and(|cut| m.created_seq <= cut) {
        return Ok(false);
    }
    Ok(window.allows(ctx.tx, actor, view, m)?)
}

/// [`readable`] without the lockdown's `restrict_expensive` window: whether live message
/// `m` is above the member's floor and allowed by the stamped and current policies. For a
/// reply, which reads nothing but must not confirm a message the member cannot see.
///
/// # Errors
/// SQLite errors.
pub fn within_history(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    m: &messages::MessageRecord,
) -> Result<bool, ServiceError> {
    if m.content.is_none() {
        return Ok(false);
    }
    let window = Window::load(ctx.tx, actor, view)?;
    Ok(window.allows(ctx.tx, actor, view, m)?)
}

/// Whether `actor` reads `view`'s messages stripped: a bot without `message_content` reads
/// only what concerns it (§8.13); a DM to the bot is always whole (§8.15).
///
/// # Errors
/// SQLite errors.
pub(crate) fn strips(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
) -> Result<bool, ServiceError> {
    Ok(actor.member.bot_id.is_some()
        && view.dm.is_none()
        && crate::distrib::strip::needs_stripping(ctx.tx, actor.community, actor.id())?)
}

/// The message object of `m` as `message.history` shows it to `actor`: stripped when
/// `strip` ([`strips`]) unless it concerns the bot. Every path that hands a member a message
/// object (`message.history`, `message.get`, `channel.pins`) uses this.
///
/// # Errors
/// SQLite errors.
pub(crate) fn shown(
    ctx: &Ctx<'_>,
    actor: &Actor,
    m: &messages::MessageRecord,
    strip: bool,
) -> Result<Message, ServiceError> {
    let mut message = views::message(ctx.tx, actor.community, m, actor.id())?;
    if strip {
        let replied = match message.reply_to {
            Some(r) => crate::distrib::strip::message_author(ctx.tx, actor.community, r)?,
            None => None,
        };
        crate::distrib::strip::strip_message(&mut message, actor.id(), replied);
    }
    Ok(message)
}

/// `message.get`: one live message of the envelope's channel as `message.history` would show
/// it now (§8.5): `NOT_FOUND` unless the member may read it under the history rules, a
/// lockdown's `restrict_expensive` window included.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND`, `FORBIDDEN`, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>, body: &Get) -> Handled {
    let (view, m) = crate::service::messages::edit::live_message(ctx, body.message_id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    if !readable(ctx, &actor, &view, &m)? {
        return Err(ErrorBody::not_found().into());
    }
    let strip = strips(ctx, &actor, &view)?;
    ok(&shown(ctx, &actor, &m, strip)?)
}

/// `message.history`: live messages above the member's floor, allowed by both the stamped
/// and the current history policy; `has_more` in the requested direction. A page stops
/// before its messages exceed `PAGE_BYTES` of JSON, so it always fits one frame;
/// `has_more` is then true. Under a lockdown's `restrict_expensive` only the newest
/// `EXPENSIVE_HISTORY_DEPTH` sequences are served to anyone but the owner (`lock_query`).
// SPEC: when only `before` (or nothing) is given the page is the newest messages below it;
// with `after` it is the oldest above it. Either way the page is returned in ascending order.
///
/// # Errors
/// `NOT_FOUND` (no such channel, or one the member cannot view), `FORBIDDEN` (no
/// `READ_MESSAGE_HISTORY`, §10.4; `reason: "lockdown"` for a page beyond `restrict_expensive`'s
/// line), `INTERNAL`.
pub fn history(ctx: &mut Ctx<'_>, body: &History) -> Handled {
    let ch = channel_of(ctx)?;
    let actor = ctx.actor()?.clone();
    // A channel the member cannot view does not exist for it (§11, permissions §6).
    let view = ctx.visible_channel(ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let window = Window::load(ctx.tx, &actor, &view)?;
    let (head, floor) = (window.head, window.floor());
    let low = floor.max(body.after.unwrap_or(0));
    let high = body.before.unwrap_or(u64::MAX);
    let ascending = body.after.is_some();
    let cut = expensive_cut(&actor, head, ctx.now_ms);
    if let Some(cut) = cut {
        // `restrict_expensive` (§8.10): a page that starts beyond the newest
        // `EXPENSIVE_HISTORY_DEPTH` sequences is refused; one that crosses the line is
        // shortened to it below, with `has_more`.
        let beyond = if ascending {
            low < cut
        } else {
            high <= cut.saturating_add(1)
        };
        if beyond {
            return Err(lockdown_denial().into());
        }
    }
    let fetch = Fetch {
        range: (low, high),
        ascending,
        limit: body.limit,
        cut,
    };
    let (page, mut has_more) = readable_page(ctx, &actor, &view, &window, fetch)?;
    // In fetch order (nearest to the cursor first), so a page cut short by its byte budget
    // ends where the next request starts: `before` its lowest sequence, or `after` its
    // highest.
    let mut out = Vec::with_capacity(page.len());
    let mut budget = Budget::new(PAGE_BYTES);
    let strip = strips(ctx, &actor, &view)?;
    for m in &page {
        let message = shown(ctx, &actor, m, strip)?;
        // The first message always goes: the limits make every message fit the budget on
        // its own (`MESSAGE_JSON_MAX`).
        if !budget.take(json_len(&message)) {
            has_more = true;
            break;
        }
        out.push(message);
    }
    if !ascending {
        out.reverse();
    }
    ok(&HistoryPage {
        messages: out,
        has_more,
        floor,
    })
}

/// One `message.history` read: the exclusive sequence range, the direction, the page size and
/// a lockdown's `restrict_expensive` line.
#[derive(Debug, Clone, Copy)]
struct Fetch {
    range: (u64, u64),
    ascending: bool,
    limit: u32,
    cut: Option<u64>,
}

/// The live messages of the page the member may read, nearest the cursor first, and whether
/// more exist past them. A batch whose every message the policy stamped on it hides is
/// skipped, the cursor jumping past that revision's hidden run, so a page that says more
/// exist always holds a message to continue from. The loop ends: every pass moves the cursor
/// past at least one message.
fn readable_page(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    window: &Window,
    mut f: Fetch,
) -> Result<(Vec<messages::MessageRecord>, bool), ServiceError> {
    let limit = f.limit as usize;
    loop {
        let (c, ch) = (actor.community, view.id());
        let mut page = messages::page(ctx.tx, c, ch, f.range, f.ascending, f.limit + 1)?;
        let fetched = page.len();
        if let Some(cut) = f.cut {
            // Newest first here, so the rows at or below the line are the tail.
            page.retain(|m| m.created_seq > cut);
        }
        // `has_more` stays true when the line hid older messages: they exist, the lockdown
        // withholds them, and the next page says why.
        let cut_some = page.len() < fetched;
        let has_more = fetched > limit || cut_some;
        page.truncate(limit);
        let edge = page.last().cloned();
        let mut visible = Vec::with_capacity(page.len());
        for m in page {
            if window.allows(ctx.tx, actor, view, &m)? {
                visible.push(m);
            }
        }
        let Some(edge) = edge.filter(|_| visible.is_empty() && fetched > limit && !cut_some) else {
            return Ok((visible, has_more));
        };
        let run = window.hidden_run(ctx.tx, actor, view, &edge)?;
        let seq = edge.created_seq;
        if f.ascending {
            f.range.0 = run.map_or(seq, |(_, last)| last.max(seq));
        } else {
            f.range.1 = run.map_or(seq, |(first, _)| first.min(seq));
        }
    }
}
