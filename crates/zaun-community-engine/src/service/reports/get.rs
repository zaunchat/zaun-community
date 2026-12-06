//! `report.get` (specification §8.10, permissions §4.6).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::report::Get;

use crate::repo::moderation::reports;
use crate::service::reports::list::visible;
use crate::service::reports::view::{Viewer, render};
use crate::service::{Ctx, Handled, ok};

/// `report.get`: `MANAGE_REPORTS`, or the reporter for their own report (without the
/// moderators' resolution data). Evidence snapshots from `evidence_from` on, as many as fit
/// `REPORT_SNAPSHOT_BYTES`; `evidence_next` names where the rest continue.
///
/// # Errors
/// `FORBIDDEN` (neither moderator nor reporter, whether or not the report exists),
/// `NOT_FOUND`, `INTERNAL`.
pub(crate) fn get(ctx: &mut Ctx<'_>, body: &Get) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let from = body.evidence_from as usize;
    let own = reports::get(ctx.tx, c, body.report_id)?.filter(|r| r.reporter == actor.id());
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
