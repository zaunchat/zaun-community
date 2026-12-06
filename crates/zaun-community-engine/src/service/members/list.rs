//! `member.list` (specification §8.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::{List, Page};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::repo::members;
use crate::repo::members::pages as mr_list;
use crate::repo::members::pages::PageQuery;
use crate::service::common::budget::{fit, json_len};
use crate::service::common::views;
use crate::service::lockdown::query::member_page_limit;
use crate::service::members::view;
use crate::service::members::view::Viewer;
use crate::service::{Ctx, Handled, ok};

/// `member.list`: members by id (or by join time with `order: "joined"`, only those joined
/// after `joined_after` when given), as the viewer may see them; `pending` members only for
/// `APPROVE_MEMBERS`; `next` when a further page exists. A page stops sooner when its
/// members' JSON would pass `PAGE_BYTES` (each may hold `ROLES_PER_COMMUNITY` roles; the
/// first always goes). Under a lockdown's `restrict_expensive` everyone but the owner and
/// `BAN_MEMBERS` / `MANAGE_SAFETY` holders gets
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
    let query = PageQuery {
        after: body.after,
        limit: page.saturating_add(1),
        with_pending: viewer.admissions,
        order: body.order.unwrap_or_default(),
        joined_after: body.joined_after,
    };
    let ids = mr_list::page(ctx.tx, c, &query)?;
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
