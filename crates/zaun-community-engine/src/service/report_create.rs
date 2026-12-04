//! `report.create` (specification §8.10, permissions §4.6, `schema.md` retention caps).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{ReportStatus, ReportTarget};
use zaun_community_protocol::command::report::{Create, Created};
use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::ids::{MessageId, ReportId};
use zaun_community_protocol::model::{HistoryAccess, MembershipState as S};

use super::message_history::policy_low;
use super::mod_evidence::{self, EvidenceRow};
use super::mod_report_ops;
use super::mod_reports::{self, ReportRow};
use super::report_view::announce;
use super::{Actor, ChannelView, Ctx, Handled, ServiceError, floor_of, ok};
use crate::repo::messages::{self, MessageRecord};
use crate::repo::{channels, counters, members};

/// Reports one member may file per 24 h.
const PER_DAY: u64 = 10;
/// Unresolved reports per reporter and per community (`schema.md`).
const OPEN_PER_REPORTER: u64 = 20;
const OPEN_PER_COMMUNITY: u64 = 5_000;
const DAY_MS: u64 = 24 * 3_600_000;
/// `retry_after_ms` when a cap on unresolved reports is reached.
// SPEC: the caps free up only when moderators resolve reports; one hour is a hint.
const CAP_RETRY_MS: u64 = 3_600_000;

/// The rate limits and caps on filing reports.
// SPEC: §11's RATE_LIMITED has no `reports` scope; the scope is `member` or `community` with
// category `reports`. The per-member limit (10 per 24 h) is counted from the stored reports, so
// it survives restarts.
fn limits(ctx: &Ctx<'_>, actor: &Actor) -> Result<(), ServiceError> {
    let (c, now) = (actor.community, ctx.now_ms);
    let limited = |retry, scope| ErrorBody::rate_limited(retry, scope, Some(RateCategory::Reports));
    let since = now.saturating_sub(DAY_MS);
    let (filed, oldest) = mod_report_ops::filed_since(ctx.tx, c, actor.id(), since)?;
    if filed >= PER_DAY {
        let retry = oldest.map_or(DAY_MS, |o| o.saturating_add(DAY_MS).saturating_sub(now));
        return Err(limited(retry.max(1), RateScope::Member).into());
    }
    if mod_report_ops::unresolved(ctx.tx, c, Some(actor.id()))? >= OPEN_PER_REPORTER {
        return Err(limited(CAP_RETRY_MS, RateScope::Member).into());
    }
    if mod_report_ops::unresolved(ctx.tx, c, None)? >= OPEN_PER_COMMUNITY {
        return Err(limited(CAP_RETRY_MS, RateScope::Community).into());
    }
    Ok(())
}

/// Message `id` if `actor` can read it now: live, in a channel it can view with
/// `READ_MESSAGE_HISTORY`, above its floor and allowed by the channel's current and stamped
/// history policies (as `message.history`); else `NOT_FOUND`.
fn readable(ctx: &Ctx<'_>, actor: &Actor, id: MessageId) -> Result<MessageRecord, ServiceError> {
    let c = actor.community;
    let msg = messages::get(ctx.tx, c, id)?.filter(|m| m.content.is_some());
    let view = match &msg {
        Some(m) => ChannelView::load(ctx.tx, c, m.channel_id)?
            .filter(|v| !v.hides_from(ctx.actor().map(|a| a.id()).unwrap_or(m.author))),
        None => None,
    };
    let (Some(msg), Some(view)) = (msg, view) else {
        return Err(ErrorBody::not_found().into());
    };
    let read = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
    let chp = actor.resolver(ctx.now_ms).channel(&view.input());
    let head = counters::channel(ctx.tx, c, view.id())?.head;
    let floor = floor_of(ctx.tx, actor, view.id())?.max(policy_low(view.rec.history, head));
    // As `message.history`: the policy stamped on the message applies too; a missing
    // revision fails closed.
    let stamped = if msg.policy_rev == view.rec.history_rev {
        view.rec.history
    } else {
        channels::policy(ctx.tx, c, view.id(), msg.policy_rev)?.unwrap_or(HistoryAccess::LastN(0))
    };
    let floor = floor.max(policy_low(stamped, head));
    if chp.has(read) && msg.created_seq > floor {
        Ok(msg)
    } else {
        Err(ErrorBody::not_found().into())
    }
}

/// `report.create`: by a `probation` or `active` member, about a member it can see or a
/// message it can read, with host snapshots of the evidence it selected.
///
/// # Errors
/// `NOT_FOUND` (target or evidence not visible), `BAD_REQUEST` (reporting oneself),
/// `RATE_LIMITED`, `INTERNAL`.
pub(super) fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let (c, now) = (actor.community, ctx.now_ms);
    limits(ctx, &actor)?;
    let target_member = match body.target {
        // SPEC: a reported member must be "visible to the reporter"; pending members (seen only
        // by approvers) are not.
        ReportTarget::Member(m) => match members::get(ctx.tx, c, m)? {
            Some(rec) if rec.state != S::Pending => m,
            _ => return Err(ErrorBody::not_found().into()),
        },
        ReportTarget::Message(id) => readable(ctx, &actor, id)?.author,
    };
    // SPEC: reporting oneself (or one's own message) is refused.
    if target_member == actor.id() {
        return Err(ErrorBody::bad_request(Some("target")).into());
    }
    let mut evidence = Vec::with_capacity(body.evidence_message_ids.len());
    for id in &body.evidence_message_ids {
        let m = readable(ctx, &actor, *id)?;
        evidence.push(EvidenceRow {
            channel: m.channel_id,
            message: m.message_id,
            author: m.author,
            snapshot: m.content,
            embeds: m.embeds,
            message_at: m.created_at,
        });
    }
    let row = ReportRow {
        id: ctx.new_id(ReportId::random)?,
        reporter: actor.id(),
        target: body.target,
        target_member,
        category: body.category,
        description: body.description.clone(),
        status: ReportStatus::Open,
        reviewer: None,
        outcome: None,
        note: None,
        created_at: now,
        closed_at: None,
    };
    mod_reports::insert(ctx.tx, c, &row)?;
    for (i, e) in evidence.iter().enumerate() {
        mod_evidence::insert(ctx.tx, c, row.id, i, e)?;
    }
    announce(ctx.tx, c, now, actor.id(), &row, true)?;
    ok(&Created { report_id: row.id })
}
