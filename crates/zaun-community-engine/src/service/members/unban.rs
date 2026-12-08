//! `member.unban` (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::command::member::Unban;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{Top, members};

use crate::prelude::*;
use crate::repo::bans;

/// `member.unban`: `BAN_MEMBERS`, and a top position strictly above the banning actor's at
/// ban time (owner exempt; permissions §4.3, S4). The ban is `ban_id`, or `member_id`'s.
/// Deletes the ban only; the member moves to `left` and must pass admission again
/// (governance.md §3). Audited with the reason; `member.unbanned` to the holders of
/// `BAN_MEMBERS` or `VIEW_AUDIT_LOG`.
///
/// # Errors
/// `FORBIDDEN` (`hierarchy`), `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub fn unban(ctx: &mut Ctx<'_>, body: &Unban) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let ban_id = match (body.ban_id, body.member_id) {
        (Some(b), _) => Some(b),
        (None, Some(m)) => bans::of_member(ctx.tx, c, m)?,
        (None, None) => None,
    }
    .ok_or_else(ErrorBody::not_found)?;
    let (m, position) = bans::member_of(ctx.tx, c, ban_id)?.ok_or_else(ErrorBody::not_found)?;
    let banned_by = position.map_or(Top::Owner, Top::Position);
    members::unban(&ctx.party()?, banned_by).map_err(|r| ctx.refuse(&r))?;
    bans::unban(ctx.tx, c, ban_id, m)?;
    crate::service::members::ban::ban_changed(ctx, false, m, body.reason.clone())?;
    // SPEC: §8.8 lists a `ban` target kind, but `audit_log.target_kind` (schema.md) has no
    // `ban`; the unbanned member is the target.
    ctx.audit(
        "member.unban",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "state": [S::Banned, S::Left] }),
    )?;
    ok(&Empty {})
}
