//! `community.get` (specification §8.1).

use zaun_community_protocol::command::community::Info;
use zaun_community_protocol::envelope::ErrorBody;

use crate::repo::communities;
use crate::service::common::views;
use crate::service::{Ctx, Handled, ok};

/// `community.get`: the signed descriptor and delegation, the profile and the owner.
///
/// # Errors
/// `NOT_FOUND` if the community row vanished, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.community()?;
    let rec = communities::get(ctx.tx, c)?.ok_or_else(ErrorBody::not_found)?;
    let owner_id = rec.owner_member_id.ok_or_else(ErrorBody::not_found)?;
    let (descriptor, delegation) = views::signed_pair(&rec);
    ok(&Info {
        descriptor,
        delegation,
        profile: views::profile(&rec),
        owner_id,
    })
}
