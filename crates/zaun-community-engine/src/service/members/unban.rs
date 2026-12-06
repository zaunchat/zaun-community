//! `member.unban` (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Unban;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{Top, members};

use crate::repo::bans;
use crate::service::{Ctx, Handled, ok};

/// `member.unban`: `BAN_MEMBERS`, and a top position strictly above the banning actor's at
/// ban time (owner exempt; permissions §4.3, S4). Deletes the ban only; the member moves to
/// `left` and must pass admission again (governance.md §3). Audited.
///
/// # Errors
/// `FORBIDDEN` (`hierarchy`), `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub fn unban(ctx: &mut Ctx<'_>, body: &Unban) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let (m, position) =
        bans::member_of(ctx.tx, c, body.ban_id)?.ok_or_else(ErrorBody::not_found)?;
    let banned_by = position.map_or(Top::Owner, Top::Position);
    members::unban(&ctx.party()?, banned_by).map_err(|r| ctx.refuse(&r))?;
    bans::unban(ctx.tx, c, body.ban_id, m)?;
    // SPEC: §8.8 lists a `ban` target kind, but `audit_log.target_kind` (schema.md) has no
    // `ban`; the unbanned member is the target.
    ctx.audit(
        "member.unban",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        None,
        &json!({ "state": [S::Banned, S::Left] }),
    )?;
    ok(&Empty {})
}
