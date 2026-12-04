//! `message.history` with history floors (specification §8.5, §10.6, ADR-0014).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{History, HistoryPage};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::PAGE_BYTES;
use zaun_community_protocol::model::HistoryAccess;

use super::budget::{Budget, json_len};
use super::chan::floor_of;
use super::message::channel_of;
use super::moderation::lock_query::{expensive_cut, lockdown_denial};
use super::{ChannelView, Ctx, Handled, ok, views};
use crate::repo::{channels, counters, messages};

/// The lowest sequence a policy hides at head `head`: `last_n(n)` hides up to `head − n`;
/// the other policies are expressed by the member's floor alone.
#[must_use]
pub fn policy_low(policy: HistoryAccess, head: u64) -> u64 {
    match policy {
        HistoryAccess::LastN(n) => head.saturating_sub(u64::from(n)),
        HistoryAccess::Full | HistoryAccess::SinceJoined | HistoryAccess::None => 0,
    }
}

/// `message.history`: live messages above the member's floor, allowed by both the stamped
/// and the current history policy; `has_more` in the requested direction. A page stops
/// before its messages exceed `PAGE_BYTES` of JSON, so it always fits one frame;
/// `has_more` is then true. Under a lockdown's
/// `restrict_expensive` only the newest `EXPENSIVE_HISTORY_DEPTH` sequences are served to
/// anyone but the owner (`lock_query`).
/// Whether `actor` may read message `m` of `view`'s channel now under the history rules of
/// `message.history` (§10.6): above the member's floor, allowed by the policy stamped on the
/// message and by the current one, and within a lockdown's `restrict_expensive` window. The
/// caller has checked `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`.
///
/// # Errors
/// SQLite errors.
pub fn readable(
    ctx: &Ctx<'_>,
    actor: &super::Actor,
    view: &ChannelView,
    m: &messages::MessageRecord,
) -> Result<bool, super::ServiceError> {
    if m.content.is_none() {
        return Ok(false);
    }
    let ch = view.id();
    let head = counters::channel(ctx.tx, actor.community, ch)?.head;
    let floor = floor_of(ctx.tx, actor, ch)?.max(policy_low(view.rec.history, head));
    if m.created_seq <= floor {
        return Ok(false);
    }
    if expensive_cut(actor, head, ctx.now_ms).is_some_and(|cut| m.created_seq <= cut) {
        return Ok(false);
    }
    let stamped = if m.policy_rev == view.rec.history_rev {
        view.rec.history
    } else {
        channels::policy(ctx.tx, actor.community, ch, m.policy_rev)?
            .unwrap_or(HistoryAccess::LastN(0))
    };
    Ok(m.created_seq > policy_low(stamped, head))
}

// SPEC: when only `before` (or nothing) is given the page is the newest messages below it;
// with `after` it is the oldest above it. Either way the page is returned in ascending order.
///
/// # Errors
/// `NOT_FOUND` (no such channel), `FORBIDDEN` (no `VIEW_CHANNEL` + `READ_MESSAGE_HISTORY`,
/// §10.4; `reason: "lockdown"` for a page beyond `restrict_expensive`'s line), `INTERNAL`.
pub fn history(ctx: &mut Ctx<'_>, body: &History) -> Handled {
    let ch = channel_of(ctx)?;
    let actor = ctx.actor()?.clone();
    let view = ChannelView::load(ctx.tx, actor.community, ch)?
        .filter(|v| !v.hides_from(actor.id()))
        .ok_or_else(ErrorBody::not_found)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let head = counters::channel(ctx.tx, actor.community, ch)?.head;
    let floor = floor_of(ctx.tx, &actor, ch)?.max(policy_low(view.rec.history, head));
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
    let mut page = messages::page(
        ctx.tx,
        actor.community,
        ch,
        (low, high),
        ascending,
        body.limit + 1,
    )?;
    let fetched = page.len();
    if let Some(cut) = cut {
        // Newest first here, so the rows at or below the line are the tail.
        page.retain(|m| m.created_seq > cut);
    }
    // `has_more` stays true when the line hid older messages: they exist, the lockdown
    // withholds them, and the next page says why.
    let mut has_more = fetched > body.limit as usize || page.len() < fetched;
    page.truncate(body.limit as usize);
    // In fetch order (nearest to the cursor first), so a page cut short by its byte budget
    // ends where the next request starts: `before` its lowest sequence, or `after` its
    // highest.
    let mut out = Vec::with_capacity(page.len());
    let mut budget = Budget::new(PAGE_BYTES);
    // A bot without `message_content` reads only what concerns it (§8.13).
    // A DM to the bot is always whole (§8.15).
    let strip = actor.member.bot_id.is_some()
        && view.dm.is_none()
        && crate::distrib::strip::needs_stripping(ctx.tx, actor.community, actor.id())?;
    for m in &page {
        let stamped = if m.policy_rev == view.rec.history_rev {
            view.rec.history
        } else {
            // A missing revision fails closed: `last_n(0)` hides everything.
            channels::policy(ctx.tx, actor.community, ch, m.policy_rev)?
                .unwrap_or(HistoryAccess::LastN(0))
        };
        if m.created_seq > policy_low(stamped, head) {
            let mut message = views::message(ctx.tx, actor.community, m, actor.id())?;
            if strip {
                let replied = match message.reply_to {
                    Some(r) => crate::distrib::strip::message_author(ctx.tx, actor.community, r)?,
                    None => None,
                };
                crate::distrib::strip::strip_message(&mut message, actor.id(), replied);
            }
            // The first message always goes: the limits make every message fit the budget on
            // its own (`MESSAGE_JSON_MAX`).
            if !budget.take(json_len(&message)) {
                has_more = true;
                break;
            }
            out.push(message);
        }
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
