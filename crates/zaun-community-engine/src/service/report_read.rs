//! `report.list` and `report.get` (specification §8.10, permissions §4.6). A moderator never
//! sees reports about themselves; the reported member never sees the report.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::report::{Get, List, Page};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::ReportId;

use crate::repo::moderation::reports::{self as mod_reports, ReportRow};
use crate::service::budget::{Budget, json_len};
use crate::service::moderation::report_view::{Viewer, render};
use crate::service::{Ctx, Handled, ServiceError, ok};
use zaun_community_protocol::limits::PAGE_BYTES;

/// Report `id` as a moderator may act on it: `NOT_FOUND` when missing or about the actor.
// SPEC: permissions §4.6 lets the owner see reports about themselves; specification §8.10
// ("never sent to the reported member") wins, so nobody sees reports about themselves.
///
/// # Errors
/// `NOT_FOUND`, `NOT_BOUND`, SQLite errors.
pub(super) fn visible(ctx: &Ctx<'_>, id: ReportId) -> Result<ReportRow, ServiceError> {
    let actor = ctx.actor()?;
    mod_reports::get(ctx.tx, actor.community, id)?
        .filter(|r| r.target_member != actor.id())
        .ok_or_else(|| ErrorBody::not_found().into())
}

/// `report.list`: `MANAGE_REPORTS`; queue order (oldest first), `next` when more follow.
///
/// # Errors
/// `FORBIDDEN`, `BAD_REQUEST` (`after` is not a report the actor can see), `INTERNAL`.
pub(super) fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let after = match body.after {
        Some(id) => {
            let r = visible(ctx, id).map_err(|_| ErrorBody::bad_request(Some("after")))?;
            Some((r.created_at, r.id))
        }
        None => None,
    };
    let limit = body.limit as usize;
    let mut rows = mod_reports::page(
        ctx.tx,
        actor.community,
        body.status,
        after,
        actor.id(),
        body.limit.saturating_add(1),
    )?;
    let mut more = rows.len() > limit;
    rows.truncate(limit);
    // Within `PAGE_BYTES`: the first report always goes (each one fits on its own, its
    // snapshots bounded by `REPORT_SNAPSHOT_BYTES`); `next` resumes after the last one sent.
    let mut budget = Budget::new(PAGE_BYTES);
    let mut reports = Vec::with_capacity(rows.len());
    let mut last = None;
    for r in &rows {
        let view = (&actor, Viewer::Moderator);
        let report = render(ctx.tx, actor.community, r, view, ctx.now_ms, 0)?;
        if !budget.take(json_len(&report)) {
            more = true;
            break;
        }
        last = Some(r.id);
        reports.push(report);
    }
    let next = last.filter(|_| more);
    ok(&Page { reports, next })
}

/// `report.get`: `MANAGE_REPORTS`, or the reporter for their own report (without the
/// moderators' resolution data). Evidence snapshots from `evidence_from` on, as many as fit
/// `REPORT_SNAPSHOT_BYTES`; `evidence_next` names where the rest continue.
///
/// # Errors
/// `FORBIDDEN` (neither moderator nor reporter, whether or not the report exists),
/// `NOT_FOUND`, `INTERNAL`.
pub(super) fn get(ctx: &mut Ctx<'_>, body: &Get) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let from = body.evidence_from as usize;
    let own = mod_reports::get(ctx.tx, c, body.report_id)?.filter(|r| r.reporter == actor.id());
    if let Some(row) = own {
        let viewer = if cp.has(Permissions::MANAGE_REPORTS) {
            Viewer::Moderator
        } else {
            Viewer::Reporter
        };
        return ok(&render(
            ctx.tx,
            c,
            &row,
            (&actor, viewer),
            ctx.now_ms,
            from,
        )?);
    }
    ctx.require(None, true, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    let view = (&actor, Viewer::Moderator);
    ok(&render(ctx.tx, c, &row, view, ctx.now_ms, from)?)
}
