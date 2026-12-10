//! `member.get` (specification §8.3).

use zaun_community_protocol::command::member::Get;

use zaun_community_protocol::command::object::Member;

use crate::prelude::*;
use crate::service::common::views;
use crate::service::members::view;
use crate::service::members::view::Viewer;

/// `member.get`: `NOT_FOUND` for a member that left, was banned, or is `pending` and the
/// viewer lacks `APPROVE_MEMBERS`.
///
/// # Errors
/// `NOT_FOUND`, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>, body: &Get) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let viewer = Viewer::of(ctx)?;
    let target = view::target(ctx, body.member_id)?;
    let mut m = view::object(ctx.tx, target.community, &target.member, viewer)?;
    views::with_voice(ctx.tx, target.community, ctx.actor()?, &mut m, ctx.now_ms)?;
    ok(&m)
}

/// Member `m` as `viewer` sees it with `member.get`, or `None` where `member.get` answers
/// `NOT_FOUND`.
///
/// # Errors
/// SQLite errors (`INTERNAL`), `NOT_BOUND`.
pub(crate) fn shown(
    ctx: &Ctx<'_>,
    c: CommunityId,
    m: MemberId,
    viewer: Viewer,
) -> Result<Option<Member>, ServiceError> {
    let Some(rec) = crate::repo::members::get(ctx.tx, c, m)? else {
        return Ok(None);
    };
    if !view::visible(&rec, viewer) {
        return Ok(None);
    }
    let mut object = view::object(ctx.tx, c, &rec, viewer)?;
    views::with_voice(ctx.tx, c, ctx.actor()?, &mut object, ctx.now_ms)?;
    Ok(Some(object))
}
