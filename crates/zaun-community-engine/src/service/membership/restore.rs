//! `membership.restore` (specification §8.9).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::Restore;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members;

use crate::service::membership::suspend::respond;
use crate::service::membership::{transitions, view};
use crate::service::{Ctx, Handled};

/// Restores a `suspended` member to its previous state.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn restore(ctx: &mut Ctx<'_>, body: &Restore) -> Handled {
    ctx.require(None, true, Permissions::empty())?;
    let (c, now, m) = (ctx.community()?, ctx.now_ms, body.member_id);
    let subject = view::target(ctx, m)?;
    let state = subject.state();
    members::restore(&ctx.party()?, &subject.party(now), state).map_err(|r| ctx.refuse(&r))?;
    let previous = subject.member.state_before_suspension.unwrap_or(S::Active);
    transitions::restore(ctx.tx, c, m)?;
    view::emit_updated(ctx, m, previous, None)?;
    let change = json!({ "state": [S::Suspended, previous] });
    let target = ("member", Some(m.as_bytes().to_vec()));
    ctx.audit("membership.restore", target, None, None, &change)?;
    respond(ctx, m)
}
