//! `membership.pending`: the approval queue, a page at a time (specification §8.9).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::{Pending, PendingPage};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::repo;
use crate::service::common::budget::{fit, json_len};
use crate::service::membership::{queue, view};
use crate::service::{Ctx, Handled, ok};

/// `membership.pending`: the approval queue by member id, with `note` and `admission`; cut
/// sooner when the members' JSON would pass `PAGE_BYTES` (the first always goes), `next`
/// resuming after the last one sent.
///
/// # Errors
/// `FORBIDDEN`, `INTERNAL`.
pub fn pending(ctx: &mut Ctx<'_>, body: &Pending) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let mut ids = queue::pending_ids(ctx.tx, c, body.after, body.limit.saturating_add(1))?;
    let more = ids.len() > body.limit as usize;
    ids.truncate(body.limit as usize);
    let mut list = Vec::with_capacity(ids.len());
    for m in &ids {
        let Some(rec) = repo::members::get(ctx.tx, c, *m)? else {
            continue;
        };
        let mut object = view::moderated(ctx.tx, c, &rec)?;
        object.note = queue::request_of(ctx.tx, c, *m)?.and_then(|(_, note, _)| note);
        list.push(object);
    }
    let next = if fit(&mut list, PAGE_BYTES, json_len) {
        list.last().map(|m| m.member_id)
    } else if more {
        ids.last().copied()
    } else {
        None
    };
    ok(&PendingPage {
        members: list,
        next,
    })
}
