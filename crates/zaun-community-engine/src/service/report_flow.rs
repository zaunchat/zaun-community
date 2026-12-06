//! `report.review` and `report.resolve` (specification §8.10, permissions §4.6): the report
//! workflow `open` → `reviewing` → `resolved`. A sanction is a separate moderation command.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::ReportStatus;
use zaun_community_protocol::command::report::{Resolve, Review};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::ReportId;

use crate::repo::moderation::{report_status as mod_report_ops, reports as mod_reports};
use crate::service::moderation::report_read::visible;
use crate::service::moderation::report_view::{Viewer, announce, render};
use crate::service::{Ctx, Handled, ServiceError, ok};

/// Reloads report `id` after a change, announces `report.updated`, and answers the report.
fn updated(ctx: &mut Ctx<'_>, id: ReportId) -> Handled {
    let actor = ctx.actor()?.clone();
    let (c, now) = (actor.community, ctx.now_ms);
    let row = mod_reports::get(ctx.tx, c, id)?
        .ok_or_else(|| ServiceError::Internal("report vanished".into()))?;
    announce(ctx.tx, c, now, actor.id(), &row, false)?;
    ok(&render(
        ctx.tx,
        c,
        &row,
        (&actor, Viewer::Moderator),
        now,
        0,
    )?)
}

/// `report.review`: `open` → `reviewing`.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT{reason:"invalid_state"}` when not `open`, `INTERNAL`.
pub(super) fn review(ctx: &mut Ctx<'_>, body: &Review) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    if row.status != ReportStatus::Open {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let (c, me) = (ctx.community()?, ctx.actor()?.id());
    mod_report_ops::review(ctx.tx, c, row.id, me, ctx.now_ms)?;
    let target = ("report", Some(row.id.as_bytes().to_vec()));
    let changes = json!({ "status": ["open", "reviewing"] });
    ctx.audit("report.review", target, None, None, &changes)?;
    updated(ctx, row.id)
}

/// `report.resolve`: `open` or `reviewing` → `resolved` with an outcome and an optional note.
// SPEC: §8.10 gives no state rule for resolve; resolving an already resolved report is
// `CONFLICT{reason:"invalid_state"}` like `report.review`.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT{reason:"invalid_state"}`, `INTERNAL`.
pub(super) fn resolve(ctx: &mut Ctx<'_>, body: &Resolve) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    if row.status == ReportStatus::Resolved {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let (c, me) = (ctx.community()?, ctx.actor()?.id());
    let resolution = (body.outcome, body.note.as_deref());
    mod_report_ops::resolve(ctx.tx, c, row.id, me, resolution, ctx.now_ms)?;
    let old = serde_json::to_value(row.status)?;
    let changes = json!({
        "status": [old, "resolved"],
        "outcome": [null, body.outcome],
    });
    let target = ("report", Some(row.id.as_bytes().to_vec()));
    ctx.audit("report.resolve", target, None, None, &changes)?;
    updated(ctx, row.id)
}
