//! `role.reorder` (specification §8.4, permissions §2.1, §4.2): positions stay dense.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{Empty, RolePosition};
use zaun_community_protocol::command::role::Reorder;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::Role;
use zaun_community_protocol::permissions::roles::role_reorder;

use crate::repo::roles;
use crate::repo::roles::admin as mr_roles;
use crate::service::roles::{announce_moves, hierarchy_role};
use crate::service::{Ctx, Handled, ok};

/// The final positions after `moves`: every role but `@everyone`, ordered by its requested
/// (or current) position, renumbered `1..=n`. Returns the roles whose position changes.
#[must_use]
pub fn dense(table: &[Role], moves: &[(RoleId, u32)]) -> Vec<(RoleId, u32)> {
    let mut order: Vec<(u32, &Role)> = table
        .iter()
        .filter(|r| !r.id.is_everyone())
        .map(|r| {
            let to = moves
                .iter()
                .find(|(id, _)| *id == r.id)
                .map_or(r.position, |(_, p)| *p);
            (to, r)
        })
        .collect();
    order.sort_by_key(|(to, _)| *to);
    let mut out = Vec::new();
    for (rank, (_, r)) in (1u32..).zip(order) {
        if r.position != rank {
            out.push((r.id, rank));
        }
    }
    out
}

/// `role.reorder`: `MANAGE_ROLES`; every moved role below the actor before and after (owner
/// exempt); unique positions. The result is renumbered densely; moved roles are announced
/// with `role.reordered`. Audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `BAD_REQUEST`, `INTERNAL`.
pub fn reorder(ctx: &mut Ctx<'_>, body: &Reorder) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let party = ctx.party()?;
    let c = ctx.community()?;
    let table: Vec<Role> = roles::list(ctx.tx, c)?.iter().map(hierarchy_role).collect();
    let moves: Vec<(RoleId, u32)> = body
        .positions
        .iter()
        .map(|p| (p.role_id, p.position))
        .collect();
    role_reorder(&party, &table, &moves).map_err(|r| ctx.refuse(&r))?;
    let changed = dense(&table, &moves);
    mr_roles::set_positions(ctx.tx, c, &changed)?;
    let old: Vec<RolePosition> = changed
        .iter()
        .filter_map(|(id, _)| table.iter().find(|r| r.id == *id))
        .map(|r| RolePosition {
            role_id: r.id,
            position: r.position,
        })
        .collect();
    let new: Vec<RolePosition> = changed
        .iter()
        .map(|(role_id, position)| RolePosition {
            role_id: *role_id,
            position: *position,
        })
        .collect();
    announce_moves(ctx, new.clone())?;
    ctx.audit(
        "role.reorder",
        ("role", None),
        None,
        None,
        &json!({ "positions": [old, new] }),
    )?;
    ok(&Empty {})
}
