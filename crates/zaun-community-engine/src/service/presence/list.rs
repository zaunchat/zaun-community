//! `presence.list` (specification §10.5).

use zaun_community_protocol::command::presence::{List, Presences};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::service::common::budget::json_len;
use crate::service::members::get::shown;
use crate::service::members::view::Viewer;

/// `presence.list`: who is online, idle or dnd, and doing what, by member id. Without
/// `limit` every presence in one page; with it, `limit` per page, continued with `next`.
/// With `members`, the page carries the member object of each member it lists that
/// `member.get` would show. Every page stops at the byte budget (at least one presence).
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    let c = ctx.actor()?.community;
    ctx.require(None, false, Permissions::empty())?;
    let all = ctx.host.presences.borrow().list(c);
    let count = u32::try_from(all.len()).unwrap_or(u32::MAX);
    let limit = body.limit.map_or(usize::MAX, |l| l as usize);
    let viewer = if body.members {
        Some(Viewer::of(ctx)?)
    } else {
        None
    };
    let mut page = Presences {
        presences: Vec::new(),
        next: None,
        count: Some(count),
        member_count: Some(crate::repo::members::state::admitted_count(ctx.tx, c)?),
        members: Vec::new(),
    };
    // Room for the largest `next` the page may still need.
    let mut used = json_len(&page) + 64;
    let start = body
        .after
        .map_or(0, |a| all.partition_point(|p| p.member_id <= a));
    for p in all.iter().skip(start) {
        if page.presences.len() == limit {
            page.next = page.presences.last().map(|x| x.member_id);
            break;
        }
        let mut cost = json_len(p) + 1;
        let object = match viewer {
            Some(v) => shown(ctx, c, p.member_id, v)?,
            None => None,
        };
        if let Some(m) = &object {
            cost += json_len(m) + 1;
        }
        if !page.presences.is_empty() && used + cost > PAGE_BYTES {
            page.next = page.presences.last().map(|x| x.member_id);
            break;
        }
        used += cost;
        page.presences.push(p.clone());
        page.members.extend(object);
    }
    ok(&page)
}
