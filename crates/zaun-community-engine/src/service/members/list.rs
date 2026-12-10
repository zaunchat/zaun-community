//! `member.list` (specification §8.3).

use zaun_community_protocol::command::member::{List, Page};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::repo::members;
use crate::repo::members::pages;
use crate::repo::members::pages::PageQuery;
use crate::service::common::budget::{fit, json_len};
use crate::service::common::views;
use crate::service::lockdown::query::member_page_limit;
use crate::service::members::view;
use crate::service::members::view::Viewer;

/// `member.list`: members by id (or by join time with `order: "joined"`, only those joined
/// after `joined_after` when given), as the viewer may see them; `pending` members only for
/// `APPROVE_MEMBERS`; `next` when a further page exists. A page stops sooner when its
/// members' JSON would pass `PAGE_BYTES` (each may hold `ROLES_PER_COMMUNITY` roles; the
/// first always goes). Under a lockdown's `restrict_expensive` everyone but the owner and
/// `BAN_MEMBERS` / `MANAGE_SAFETY` holders gets
/// only the first page, of at most `EXPENSIVE_MEMBER_PAGE` members (`next` still says
/// whether more exist).
///
/// `query` keeps members whose display name starts with it, ignoring case (Unicode
/// lowercase); `role_id` those holding the role. Both narrow either order and page with
/// `after` as an unfiltered list does.
// SPEC: `order: "joined"` supports `query` and `role_id` too: the filters only narrow the
// rows, the cursor stays (join time, member id) of the last member shown.
///
/// # Errors
/// `NOT_FOUND` for an unknown `role_id`, `FORBIDDEN{reason:"lockdown"}` for `after` under
/// `restrict_expensive`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let viewer = Viewer::of(ctx)?;
    let c = ctx.community()?;
    // Roles are visible to every member: an unknown one is `NOT_FOUND`.
    if let Some(role) = body.role_id
        && crate::repo::roles::get(ctx.tx, c, role)?.is_none()
    {
        return Err(ErrorBody::not_found().into());
    }
    let page = member_page_limit(ctx.actor()?, body.limit, body.after.is_some(), ctx.now_ms)?;
    let limit = usize::try_from(page).unwrap_or(usize::MAX);
    let query = PageQuery {
        after: body.after,
        limit: page.saturating_add(1),
        with_pending: viewer.admissions,
        order: body.order.unwrap_or_default(),
        joined_after: body.joined_after,
        role: body.role_id,
        name_prefix: body.query.as_deref().map(str::to_lowercase),
    };
    let ids = pages::page(ctx.tx, c, &query)?;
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
