//! Role commands (specification §8.4): `role.create`, `role.update`, `role.delete`,
//! `role.reorder`. Routed by [`route`]. Checks: `permissions::roles`. Role events go to every
//! admitted member's stream (roles are visible to every member, §9.2).

#[path = "role_create.rs"]
mod create;
#[path = "role_edit.rs"]
mod edit;
#[path = "role_order.rs"]
mod order;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::RolePosition;
use zaun_community_protocol::event::{Event, RolesReordered};
use zaun_community_protocol::permissions::Role;

use crate::repo::roles::RoleRecord;
use crate::service::{Audience, Ctx, Handled, ServiceError};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::RoleCreate(b) => create::create(ctx, b),
        Command::RoleUpdate(b) => {
            crate::service::bot::unmanaged(ctx, &[b.role_id])?;
            edit::update(ctx, b)
        }
        Command::RoleDelete(b) => {
            crate::service::bot::unmanaged(ctx, &[b.role_id])?;
            edit::delete(ctx, b)
        }
        Command::RoleReorder(b) => order::reorder(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// A stored role as the hierarchy sees it.
fn hierarchy_role(r: &RoleRecord) -> Role {
    Role {
        id: r.role_id,
        permissions: r.permissions,
        position: u32::try_from(r.position).unwrap_or(0),
    }
}

/// Appends a role event to every admitted member's stream.
fn broadcast(ctx: &mut Ctx<'_>, event: &Event) -> Result<(), ServiceError> {
    ctx.emit_member(&Audience::Admitted { except: None }, event)
}

/// `role.reordered` for roles whose position the host changed; nothing when none did.
// SPEC: §8.4 lists only `role.created` / `role.deleted` for create and delete, but both move
// other roles (the new role takes the actor's top position; a delete closes the gap, §2.1),
// so the moved roles are announced with `role.reordered` as in `role.reorder`.
fn announce_moves(ctx: &mut Ctx<'_>, positions: Vec<RolePosition>) -> Result<(), ServiceError> {
    if positions.is_empty() {
        return Ok(());
    }
    broadcast(ctx, &Event::RoleReordered(RolesReordered { positions }))
}

/// The roles of `all` at or above `from`, each moved by `delta`.
fn moved(all: &[RoleRecord], from: i64, delta: i64) -> Vec<RolePosition> {
    all.iter()
        .filter(|r| !r.role_id.is_everyone() && r.position >= from)
        .map(|r| RolePosition {
            role_id: r.role_id,
            position: u32::try_from(r.position + delta).unwrap_or(0),
        })
        .collect()
}
