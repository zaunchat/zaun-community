//! `community.get` (specification §8.1).

use zaun_community_protocol::command::community::Info;
use zaun_community_protocol::signed::{CommunityDescriptor, SignedObject};

use crate::prelude::*;
use crate::repo::communities;
use crate::service::common::views;

/// `community.get`: the signed descriptor and delegation, the profile and the owner; the
/// count of admitted members (`probation`, `active`, `suspended`: not `pending`, left or
/// banned; bots included); and the stored (verified) descriptor's public fields decoded, for
/// clients that cannot decode the canonical form.
///
/// # Errors
/// `NOT_FOUND` if the community row vanished, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.community()?;
    let rec = communities::get(ctx.tx, c)?.ok_or_else(ErrorBody::not_found)?;
    let owner_id = rec.owner_member_id.ok_or_else(ErrorBody::not_found)?;
    let (descriptor, delegation) = views::signed_pair(&rec);
    let member_count = crate::repo::members::state::admitted_count(ctx.tx, c)?;
    // Verified when it was stored; a row that no longer decodes leaves the fields out.
    let d = CommunityDescriptor::decode_unverified(&rec.descriptor).ok();
    let mut info = Info {
        descriptor,
        delegation,
        profile: views::profile_with_pictures(ctx.tx, c, &rec)?,
        owner_id,
        member_count: Some(member_count),
        community_id: None,
        name: None,
        description: None,
        icon: None,
        languages: Vec::new(),
        categories: Vec::new(),
        rules: Vec::new(),
    };
    if let Some(d) = d {
        info.community_id = Some(d.community_id);
        info.name = Some(d.name);
        info.description = d.description;
        info.icon = d.icon;
        info.languages = d.languages;
        info.categories = d.categories;
        info.rules = d.rules;
    }
    ok(&info)
}
