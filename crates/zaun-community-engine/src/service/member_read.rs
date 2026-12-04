//! `member.list` and `member.get` (specification §8.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::{Get, List, Page};
use zaun_community_protocol::limits::PAGE_BYTES;

use super::super::moderation::lock_query::member_page_limit;
use super::mr_members;
use super::view::{self, Viewer};
use crate::repo::members;
use crate::service::budget::{fit, json_len};
use crate::service::{Ctx, Handled, ok, views};

/// `member.list`: members by id, as the viewer may see them; `pending` members only for
/// `APPROVE_MEMBERS`; `next` when a further page exists. A page stops sooner when its
/// members' JSON would pass `PAGE_BYTES` (each may hold `ROLES_PER_COMMUNITY` roles; the
/// first always goes). Under a lockdown's `restrict_expensive` everyone but the owner gets
/// only the first page, of at most `EXPENSIVE_MEMBER_PAGE` members (`next` still says
/// whether more exist).
///
/// # Errors
/// `FORBIDDEN{reason:"lockdown"}` for `after` under `restrict_expensive`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let viewer = Viewer::of(ctx)?;
    let c = ctx.community()?;
    let page = member_page_limit(ctx.actor()?, body.limit, body.after.is_some(), ctx.now_ms)?;
    let limit = usize::try_from(page).unwrap_or(usize::MAX);
    let ids = mr_members::page(
        ctx.tx,
        c,
        body.after,
        page.saturating_add(1),
        viewer.admissions,
    )?;
    let next = (ids.len() > limit)
        .then(|| ids.get(limit.saturating_sub(1)).copied())
        .flatten();
    let mut out = Vec::new();
    for id in ids.into_iter().take(limit) {
        if let Some(rec) = members::get(ctx.tx, c, id)? {
            let mut m = view::object(ctx.tx, c, &rec, viewer)?;
            views::with_voice(ctx.tx, c, ctx.actor()?, &mut m, ctx.now_ms)?;
            out.push(m);
        }
    }
    let next = if fit(&mut out, PAGE_BYTES, json_len) {
        out.last().map(|m| m.member_id)
    } else {
        next
    };
    ok(&Page { members: out, next })
}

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
