//! `member.bans`: the ban records, a page at a time (specification §8.3, permissions §4.3).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::{BanPage, Bans};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::repo::bans;
use crate::service::common::budget::{fit, json_len};
use crate::service::{Ctx, Handled, ok};

/// `member.bans`: ban records by id, with `next` when a further page exists; cut sooner
/// when their JSON would pass `PAGE_BYTES` (the first always goes).
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &Bans) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let limit = usize::try_from(body.limit).unwrap_or(usize::MAX);
    let mut bans = bans::page(ctx.tx, c, body.after, body.limit.saturating_add(1))?;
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
