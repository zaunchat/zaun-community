//! `member.roles.update` (specification §8.3, permissions §4.2).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::RolesUpdate;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MemberRolesUpdated};
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::roles::member_role_change;
use zaun_community_protocol::permissions::{Grant, Role};

use crate::repo::members::roles as member_roles;
use crate::repo::{members, roles};
use crate::service::members::view::Viewer;
use crate::service::members::{view, visibility};
use crate::service::roles::grants::Grants;
use crate::service::{Audience, Ctx, Handled, ServiceError, ok};

/// Loads role `id` as the hierarchy sees it; `NOT_FOUND` when missing.
///
/// # Errors
/// `NOT_FOUND`, `INTERNAL`.
pub fn role(ctx: &Ctx<'_>, id: RoleId) -> Result<Role, ServiceError> {
    let r = roles::get(ctx.tx, ctx.community()?, id)?.ok_or_else(ErrorBody::not_found)?;
    Ok(Role {
        id,
        permissions: r.permissions,
        position: u32::try_from(r.position).unwrap_or(0),
    })
}

/// `member.roles.update`: `MANAGE_ROLES`; per role H1, H2 (unless self), H4, and H3 and the
/// role's channel overrides held when assigning. Visibility changes reach the member (§9.3); the member gets
/// `member.roles_updated` on its stream, the others live. Audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &RolesUpdate) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let target = view::target(ctx, body.member_id)?;
    view::require_member(ctx, &target)?;
    let (party, subject) = (actor.party(now), target.party(now));
    let (c, m) = (actor.community, target.id());
    let mut added = Vec::with_capacity(body.add.len());
    for id in &body.add {
        added.push(role(ctx, *id)?);
    }
    // F2: the assigned roles' channel overrides must be held too (permissions §4.2).
    let grants = Grants::load(ctx.tx, c, &actor, added, now)?;
    for g in grants.list() {
        member_role_change(&party, cp.effective, &subject, &g, true).map_err(|e| ctx.refuse(&e))?;
    }
    for id in &body.remove {
        let g = Grant::from(role(ctx, *id)?);
        member_role_change(&party, cp.effective, &subject, &g, false)
            .map_err(|e| ctx.refuse(&e))?;
    }
    let before = visibility::before(ctx, &[m])?;
    let old = member_roles::list(ctx.tx, c, m)?;
    for id in &body.add {
        member_roles::add(ctx.tx, c, m, *id)?;
    }
    for id in &body.remove {
        member_roles::remove(ctx.tx, c, m, *id)?;
    }
    let new = member_roles::list(ctx.tx, c, m)?;
    visibility::apply(ctx, before)?;
    let event = Event::MemberRolesUpdated(MemberRolesUpdated {
        member_id: m,
        role_ids: new.clone(),
    });
    ctx.emit_member(&Audience::Members(vec![m]), &event)?;
    ctx.emit_live(Audience::Admitted { except: Some(m) }, &event)?;
    ctx.audit(
        "member.roles_update",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        None,
        &json!({ "role_ids": [old, new] }),
    )?;
    let rec = members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}
