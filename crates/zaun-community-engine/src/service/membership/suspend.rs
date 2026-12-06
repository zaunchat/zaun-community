//! `membership.suspend` (specification §8.9), and the reply `membership.restore` shares.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::Suspend;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members;

use crate::repo;
use crate::service::membership::{transitions, view};
use crate::service::{Ctx, Handled, ServiceError, ok};

/// Suspends a `probation` or `active` member until `until` (absent = until restored). The
/// binding stays (§6.4: a suspended member may issue what a pending one may); it holds no
/// permissions and receives no channel events. A past `until` is restored by the next tick.
///
/// # Errors
/// `FORBIDDEN` (permission or hierarchy; never the owner), `NOT_FOUND`, `CONFLICT`,
/// `INTERNAL`.
pub fn suspend(ctx: &mut Ctx<'_>, body: &Suspend) -> Handled {
    ctx.require(None, true, Permissions::empty())?;
    let (c, now, m) = (ctx.community()?, ctx.now_ms, body.member_id);
    let subject = view::target(ctx, m)?;
    let state = subject.state();
    members::suspend(&ctx.party()?, &subject.party(now), state).map_err(|r| ctx.refuse(&r))?;
    transitions::suspend(ctx.tx, c, m, state, body.until)?;
    view::emit_updated(ctx, m, S::Suspended, body.until)?;
    let change = json!({ "state": [state, S::Suspended], "suspended_until": [null, body.until] });
    let target = ("member", Some(m.as_bytes().to_vec()));
    ctx.audit(
        "membership.suspend",
        target,
        None,
        body.reason.clone(),
        &change,
    )?;
    respond(ctx, m)
}

pub(crate) fn respond(ctx: &Ctx<'_>, m: zaun_community_protocol::ids::MemberId) -> Handled {
    let c = ctx.community()?;
    let rec = repo::members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    ok(&view::moderated(ctx.tx, c, &rec)?)
}
