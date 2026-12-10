//! `member.get_many` (specification §8.3).

use zaun_community_protocol::command::member::{GetMany, Members};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::service::common::budget::json_len;
use crate::service::members::get::shown;
use crate::service::members::view::Viewer;

/// `member.get_many`: each member as `member.get` shows it, in the request's order; the ids
/// `member.get` answers `NOT_FOUND` for under `missing`. The answer stops at the byte budget
/// (at least one member): ids in neither list are asked for again.
///
/// # Errors
/// `INTERNAL`.
pub fn get_many(ctx: &mut Ctx<'_>, body: &GetMany) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let viewer = Viewer::of(ctx)?;
    let c = ctx.community()?;
    let mut out = Members::default();
    // Room for every id under `missing`, whatever fits.
    let mut used = json_len(&out) + body.member_ids.len() * 26;
    for &id in &body.member_ids {
        match shown(ctx, c, id, viewer)? {
            Some(m) => {
                let cost = json_len(&m) + 1;
                if !out.members.is_empty() && used + cost > PAGE_BYTES {
                    break;
                }
                used += cost;
                out.members.push(m);
            }
            None => out.missing.push(id),
        }
    }
    ok(&out)
}
