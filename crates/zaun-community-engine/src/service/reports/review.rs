//! `report.review` (specification §8.10, permissions §4.6), one step of the report
//! workflow `open` → `reviewing` → `resolved`. A sanction is a separate moderation command.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::ReportStatus;
use zaun_community_protocol::command::report::Review;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::ReportId;

use crate::repo::moderation::{report_status, reports};
use crate::service::reports::list::visible;
use crate::service::reports::view::{Viewer, announce, render};
use crate::service::{Ctx, Handled, ServiceError, ok};

/// Reloads report `id` after a change, announces `report.updated`, and answers the report.
pub(crate) fn updated(ctx: &mut Ctx<'_>, id: ReportId) -> Handled {
    let actor = ctx.actor()?.clone();
    let (c, now) = (actor.community, ctx.now_ms);
    let row = reports::get(ctx.tx, c, id)?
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
pub(crate) fn review(ctx: &mut Ctx<'_>, body: &Review) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    if row.status != ReportStatus::Open {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let (c, me) = (ctx.community()?, ctx.actor()?.id());
    report_status::review(ctx.tx, c, row.id, me, ctx.now_ms)?;
    let target = ("report", Some(row.id.as_bytes().to_vec()));
    let changes = json!({ "status": ["open", "reviewing"] });
    ctx.audit("report.review", target, None, None, &changes)?;
    updated(ctx, row.id)
}
