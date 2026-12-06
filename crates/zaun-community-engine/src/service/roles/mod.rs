//! Role commands (specification §8.4): `role.create`, `role.update`, `role.delete`,
//! `role.reorder`. Routed by [`route`]. Checks: `permissions::roles`. Role events go to every
//! admitted member's stream (roles are visible to every member, §9.2).

pub(crate) mod create;
pub(crate) mod delete;
pub(crate) mod grants;
pub(crate) mod reorder;
pub(crate) mod shared;
pub(crate) mod update;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, bots, not_yet};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::RoleCreate(b) => create::create(ctx, b),
        Command::RoleUpdate(b) => {
            bots::unmanaged(ctx, &[b.role_id])?;
            update::update(ctx, b)
        }
        Command::RoleDelete(b) => {
            bots::unmanaged(ctx, &[b.role_id])?;
            delete::delete(ctx, b)
        }
        Command::RoleReorder(b) => reorder::reorder(ctx, b),
        _ => not_yet(),
    }
}
