//! `membership.suspend`, `membership.restore` and `membership.pending` (specification §8.9).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::{Pending, PendingPage, Restore, Suspend};
use zaun_community_protocol::limits::PAGE_BYTES;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members;

use crate::repo::members as member_rows;
use crate::service::common::budget::{fit, json_len};
use crate::service::membership::{queue as mbr_queue, transitions as mbr_sql, view as mbr_view};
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
    let subject = mbr_view::target(ctx, m)?;
    let state = subject.state();
    members::suspend(&ctx.party()?, &subject.party(now), state).map_err(|r| ctx.refuse(&r))?;
    mbr_sql::suspend(ctx.tx, c, m, state, body.until)?;
    mbr_view::emit_updated(ctx, m, S::Suspended, body.until)?;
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

/// Restores a `suspended` member to its previous state.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn restore(ctx: &mut Ctx<'_>, body: &Restore) -> Handled {
    ctx.require(None, true, Permissions::empty())?;
    let (c, now, m) = (ctx.community()?, ctx.now_ms, body.member_id);
    let subject = mbr_view::target(ctx, m)?;
    let state = subject.state();
    members::restore(&ctx.party()?, &subject.party(now), state).map_err(|r| ctx.refuse(&r))?;
    let previous = subject.member.state_before_suspension.unwrap_or(S::Active);
    mbr_sql::restore(ctx.tx, c, m)?;
    mbr_view::emit_updated(ctx, m, previous, None)?;
    let change = json!({ "state": [S::Suspended, previous] });
    let target = ("member", Some(m.as_bytes().to_vec()));
    ctx.audit("membership.restore", target, None, None, &change)?;
    respond(ctx, m)
}

/// `membership.pending`: the approval queue by member id, with `note` and `admission`; cut
/// sooner when the members' JSON would pass `PAGE_BYTES` (the first always goes), `next`
/// resuming after the last one sent.
///
/// # Errors
/// `FORBIDDEN`, `INTERNAL`.
pub fn pending(ctx: &mut Ctx<'_>, body: &Pending) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let mut ids = mbr_queue::pending_ids(ctx.tx, c, body.after, body.limit.saturating_add(1))?;
    let more = ids.len() > body.limit as usize;
    ids.truncate(body.limit as usize);
    let mut list = Vec::with_capacity(ids.len());
    for m in &ids {
        let Some(rec) = member_rows::get(ctx.tx, c, *m)? else {
            continue;
        };
        let mut object = mbr_view::moderated(ctx.tx, c, &rec)?;
        object.note = mbr_queue::request_of(ctx.tx, c, *m)?.and_then(|(_, note, _)| note);
        list.push(object);
    }
    let next = if fit(&mut list, PAGE_BYTES, json_len) {
        list.last().map(|m| m.member_id)
    } else if more {
        ids.last().copied()
    } else {
        None
    };
    ok(&PendingPage {
        members: list,
        next,
    })
}

fn respond(ctx: &Ctx<'_>, m: zaun_community_protocol::ids::MemberId) -> Handled {
    let c = ctx.community()?;
    let rec = member_rows::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    ok(&mbr_view::moderated(ctx.tx, c, &rec)?)
}
