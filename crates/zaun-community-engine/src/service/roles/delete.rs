//! `role.delete` (specification §8.4, permissions §4.2).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::role::Delete;
use zaun_community_protocol::event::{Event, RoleDeleted};
use zaun_community_protocol::permissions::roles::role_delete;

use crate::repo::{members, roles};
use crate::service::members::visibility;
use crate::service::roles::shared::{announce_moves, broadcast, hierarchy_role, moved};
use crate::service::roles::update::load;
use crate::service::{Ctx, Handled, ok};

/// `role.delete`: `MANAGE_ROLES`, H4, not `@everyone`. Its assignments, invitation defaults
/// and overrides go in the same transaction; positions above it close the gap. Holders get
/// their visibility changes, viewers of channels that lost an override `channel.updated`.
/// Audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `BAD_REQUEST`, `INTERNAL`.
pub fn delete(ctx: &mut Ctx<'_>, body: &Delete) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let party = ctx.party()?;
    let c = ctx.community()?;
    let rec = load(ctx, body.role_id)?;
    role_delete(&party, &hierarchy_role(&rec)).map_err(|r| ctx.refuse(&r))?;
    let all = roles::list(ctx.tx, c)?;
    let holders = members::admin::holders(ctx.tx, c, rec.role_id)?;
    let before = visibility::before(ctx, &holders)?;
    let channels = roles::admin::delete(ctx.tx, c, rec.role_id)?;
    roles::admin::close_gap(ctx.tx, c, rec.position)?;
    visibility::apply(ctx, before)?;
    visibility::channels_updated(ctx, &channels)?;
    broadcast(
        ctx,
        &Event::RoleDeleted(RoleDeleted {
            role_id: rec.role_id,
        }),
    )?;
    announce_moves(ctx, moved(&all, rec.position + 1, -1))?;
    ctx.audit(
        "role.delete",
        ("role", Some(rec.role_id.as_bytes().to_vec())),
        None,
        None,
        &json!({ "name": [rec.name, null] }),
    )?;
    ok(&Empty {})
}
