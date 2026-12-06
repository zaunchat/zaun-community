//! `member.unban` and `member.bans` (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::{BanPage, Bans, Unban};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::PAGE_BYTES;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{Top, members};

use crate::repo::bans as mr_bans;
use crate::service::common::budget::{fit, json_len};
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
        mr_bans::member_of(ctx.tx, c, body.ban_id)?.ok_or_else(ErrorBody::not_found)?;
    let banned_by = position.map_or(Top::Owner, Top::Position);
    members::unban(&ctx.party()?, banned_by).map_err(|r| ctx.refuse(&r))?;
    mr_bans::unban(ctx.tx, c, body.ban_id, m)?;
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

/// `member.bans`: ban records by id, with `next` when a further page exists; cut sooner
/// when their JSON would pass `PAGE_BYTES` (the first always goes).
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &Bans) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let limit = usize::try_from(body.limit).unwrap_or(usize::MAX);
    let mut bans = mr_bans::page(ctx.tx, c, body.after, body.limit.saturating_add(1))?;
    let mut more = bans.len() > limit;
    bans.truncate(limit);
    more |= fit(&mut bans, PAGE_BYTES, json_len);
    let next = if more {
        bans.last().map(|b| b.ban_id)
    } else {
        None
    };
    ok(&BanPage { bans, next })
}
