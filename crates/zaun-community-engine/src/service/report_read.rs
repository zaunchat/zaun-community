//! `report.list` and `report.get` (specification §8.10, permissions §4.6). A moderator never
//! sees reports about themselves; the reported member never sees the report.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::report::{Get, List, Page};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::ReportId;

use super::mod_reports::{self, ReportRow};
use super::report_view::{Viewer, render};
use super::{Ctx, Handled, ServiceError, ok};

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
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = rows.last().filter(|_| more).map(|r| r.id);
    let mut reports = Vec::with_capacity(rows.len());
    for r in &rows {
        let view = (&actor, Viewer::Moderator);
        reports.push(render(ctx.tx, actor.community, r, view, ctx.now_ms)?);
    }
    ok(&Page { reports, next })
}

/// `report.get`: `MANAGE_REPORTS`, or the reporter for their own report (without the
/// moderators' resolution data).
///
/// # Errors
/// `FORBIDDEN` (neither moderator nor reporter, whether or not the report exists),
/// `NOT_FOUND`, `INTERNAL`.
pub(super) fn get(ctx: &mut Ctx<'_>, body: &Get) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let own = mod_reports::get(ctx.tx, c, body.report_id)?.filter(|r| r.reporter == actor.id());
    if let Some(row) = own {
        let viewer = if cp.has(Permissions::MANAGE_REPORTS) {
            Viewer::Moderator
        } else {
            Viewer::Reporter
        };
        return ok(&render(ctx.tx, c, &row, (&actor, viewer), ctx.now_ms)?);
    }
    ctx.require(None, true, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    let view = (&actor, Viewer::Moderator);
    ok(&render(ctx.tx, c, &row, view, ctx.now_ms)?)
}
