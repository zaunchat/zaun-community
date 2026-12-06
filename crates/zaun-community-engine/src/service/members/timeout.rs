//! `member.timeout` (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Timeout;
use zaun_community_protocol::event::{Event, MemberTimedOut};
use zaun_community_protocol::permissions::members as checks;

use crate::repo::members;
use crate::repo::members::admin as mr_members;
use crate::service::members::view::{self, Viewer};
use crate::service::{Audience, Ctx, Handled, ServiceError, ok};

/// `member.timeout`: `TIMEOUT_MEMBERS`, H1, H2, never the owner or an `ADMINISTRATOR`
/// holder, `until ≤ now + 28 days`; `null` clears and a past `until` is accepted (already
/// expired). `member.timed_out` goes to the member and to `TIMEOUT_MEMBERS` holders; audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `BAD_REQUEST`, `INTERNAL`.
pub fn timeout(ctx: &mut Ctx<'_>, body: &Timeout) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let target = view::target(ctx, body.member_id)?;
    let subject = target.party(now);
    checks::timeout(
        &actor.party(now),
        &subject,
        subject.is_admin,
        body.until,
        now,
    )
    .map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    let (c, m) = (actor.community, target.id());
    mr_members::set_timeout(ctx.tx, c, m, body.until)?;
    let to = view::with_holders(ctx, Some(m), &[Permissions::TIMEOUT_MEMBERS])?;
    let event = Event::MemberTimedOut(MemberTimedOut {
        member_id: m,
        until: body.until,
    });
    ctx.emit_member(&Audience::Members(to), &event)?;
    ctx.audit(
        "member.timeout",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "timeout_until": [target.member.timeout_until, body.until] }),
    )?;
    let rec = members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}
