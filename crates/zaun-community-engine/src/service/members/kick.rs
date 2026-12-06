//! `member.kick` (specification §6.1, §8.3). The end of the membership is in [`super::end`].

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Kick;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members as checks;

use crate::service::members::end::end;
use crate::service::members::view;
use crate::service::{Ctx, Handled, ok};

/// `member.kick`: `KICK_MEMBERS`, not self, H1, H2; the member is `probation`, `active` or
/// `suspended`. It moves to `left` (`kicked`); audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn kick(ctx: &mut Ctx<'_>, body: &Kick) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let target = view::target(ctx, body.member_id)?;
    checks::kick_or_ban(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    end(ctx, &target, false)?;
    ctx.audit(
        "member.kick",
        ("member", Some(target.id().as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "state": [target.state(), S::Left] }),
    )?;
    ok(&Empty {})
}
