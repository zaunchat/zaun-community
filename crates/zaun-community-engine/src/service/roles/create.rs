//! `role.create` (specification §8.4, permissions §4.2).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::role::Create;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::limits::ROLES_PER_COMMUNITY;
use zaun_community_protocol::permissions::roles::role_create;

use crate::repo::roles;
use crate::repo::roles::RoleRecord;
use crate::service::common::views;
use crate::service::roles::shared::{announce_moves, broadcast, moved};
use crate::service::{Ctx, Handled, ok};

/// `role.create`: `MANAGE_ROLES`; bits held by the actor (H3) unless owner/`ADMINISTRATOR`.
/// The role takes the actor's top position and every role at or above it moves up one (the
/// owner's goes above every role). Audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let party = ctx.party()?;
    let c = ctx.community()?;
    let all = roles::list(ctx.tx, c)?;
    if all.iter().filter(|r| !r.role_id.is_everyone()).count() >= ROLES_PER_COMMUNITY {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let top = all.iter().map(|r| r.position).max().unwrap_or(0);
    let permissions = body.permissions.unwrap_or(Permissions::empty());
    let position = role_create(
        &party,
        cp.effective,
        permissions,
        u32::try_from(top).unwrap_or(u32::MAX),
    )
    .map_err(|r| ctx.refuse(&r))?;
    roles::admin::shift_up(ctx.tx, c, position)?;
    let rec = RoleRecord {
        role_id: ctx.new_id(RoleId::random)?,
        name: body.name.clone(),
        permissions,
        position: i64::from(position),
        color: body.color,
        hoist: body.hoist.unwrap_or(false),
        mentionable: body.mentionable.unwrap_or(false),
        created_at: ctx.now_ms,
        managed_by: None,
    };
    roles::insert(ctx.tx, c, &rec)?;
    let object = views::role(&rec);
    broadcast(ctx, &Event::RoleCreated(object.clone()))?;
    announce_moves(ctx, moved(&all, i64::from(position), 1))?;
    ctx.audit(
        "role.create",
        ("role", Some(rec.role_id.as_bytes().to_vec())),
        None,
        None,
        &json!({ "name": [null, rec.name], "permissions": [null, rec.permissions] }),
    )?;
    ok(&object)
}
