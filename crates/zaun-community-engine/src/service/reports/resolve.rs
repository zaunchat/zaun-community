//! `report.resolve` (specification §8.10, permissions §4.6).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::ReportStatus;
use zaun_community_protocol::command::report::Resolve;
use zaun_community_protocol::envelope::{ErrorBody, Reason};

use crate::repo::moderation::report_status;
use crate::service::reports::list::visible;
use crate::service::reports::review::updated;
use crate::service::{Ctx, Handled};

/// `report.resolve`: `open` or `reviewing` → `resolved` with an outcome and an optional note.
// SPEC: §8.10 gives no state rule for resolve; resolving an already resolved report is
// `CONFLICT{reason:"invalid_state"}` like `report.review`.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT{reason:"invalid_state"}`, `INTERNAL`.
pub(crate) fn resolve(ctx: &mut Ctx<'_>, body: &Resolve) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let row = visible(ctx, body.report_id)?;
    if row.status == ReportStatus::Resolved {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let (c, me) = (ctx.community()?, ctx.actor()?.id());
    let resolution = (body.outcome, body.note.as_deref());
    report_status::resolve(ctx.tx, c, row.id, me, resolution, ctx.now_ms)?;
    let old = serde_json::to_value(row.status)?;
    let changes = json!({
        "status": [old, "resolved"],
        "outcome": [null, body.outcome],
    });
    let target = ("report", Some(row.id.as_bytes().to_vec()));
    ctx.audit("report.resolve", target, None, None, &changes)?;
    updated(ctx, row.id)
}
