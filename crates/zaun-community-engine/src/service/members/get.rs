//! `member.get` (specification §8.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Get;

use crate::service::common::views;
use crate::service::members::view;
use crate::service::members::view::Viewer;
use crate::service::{Ctx, Handled, ok};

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
