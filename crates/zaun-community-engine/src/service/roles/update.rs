//! `role.update` and `role.delete` (specification §8.4, permissions §4.2).

use serde_json::{Map, Value, json};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::role::{Delete, Update};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, RoleDeleted};
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::permissions::roles::{role_delete, role_update};

use crate::repo::roles::{self, RoleRecord};
use crate::service::roles::{announce_moves, broadcast, hierarchy_role, moved};
use crate::service::{Audience, Ctx, Handled, ServiceError, common::views, ok, resolve_audience};
use crate::{
    repo::{members::admin as mr_members, roles::admin as mr_roles},
    service::members::visibility,
};

/// Loads role `id` of the bound community; `NOT_FOUND` when missing.
fn load(
    ctx: &Ctx<'_>,
    id: zaun_community_protocol::ids::RoleId,
) -> Result<RoleRecord, ServiceError> {
    Ok(roles::get(ctx.tx, ctx.community()?, id)?.ok_or_else(ErrorBody::not_found)?)
}

/// `role.update`: `MANAGE_ROLES`, H4 on the role, H3 on the changed bits; `@everyone` may
/// change only `permissions`. A permission change gives its holders (every admitted member
/// for `@everyone`) their visibility changes (§9.3). Audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `BAD_REQUEST`, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let party = ctx.party()?;
    let c = ctx.community()?;
    let old = load(ctx, body.role_id)?;
    let mut rec = old.clone();
    if let Patch::Set(p) = body.permissions {
        rec.permissions = p;
    }
    let other_fields = !(body.name.is_keep()
        && body.color.is_keep()
        && body.hoist.is_keep()
        && body.mentionable.is_keep());
    role_update(
        &party,
        cp.effective,
        &hierarchy_role(&old),
        rec.permissions,
        other_fields,
    )
    .map_err(|r| ctx.refuse(&r))?;
    if let Patch::Set(name) = &body.name {
        rec.name.clone_from(name);
    }
    match body.color {
        Patch::Set(color) => rec.color = Some(color),
        Patch::Clear => rec.color = None,
        Patch::Keep => {}
    }
    if let Patch::Set(hoist) = body.hoist {
        rec.hoist = hoist;
    }
    if let Patch::Set(mentionable) = body.mentionable {
        rec.mentionable = mentionable;
    }
    let affected = if rec.permissions == old.permissions {
        Vec::new()
    } else if old.role_id.is_everyone() {
        let all = Audience::Admitted { except: None };
        resolve_audience(ctx.tx, c, &all, ctx.now_ms)?
    } else {
        mr_members::holders(ctx.tx, c, old.role_id)?
    };
    let before = visibility::before(ctx, &affected)?;
    mr_roles::update(ctx.tx, c, &rec)?;
    visibility::apply(ctx, before)?;
    let object = views::role(&rec);
    broadcast(ctx, &Event::RoleUpdated(object.clone()))?;
    ctx.audit(
        "role.update",
        ("role", Some(rec.role_id.as_bytes().to_vec())),
        None,
        None,
        &Value::Object(changes(&old, &rec)),
    )?;
    ok(&object)
}

/// `{"field": [old, new]}` for every changed field.
fn changes(old: &RoleRecord, new: &RoleRecord) -> Map<String, Value> {
    let mut out = Map::new();
    let mut put = |field: &str, a: Value, b: Value| {
        if a != b {
            out.insert(field.to_owned(), json!([a, b]));
        }
    };
    put("name", json!(old.name), json!(new.name));
    put("color", json!(old.color), json!(new.color));
    put("hoist", json!(old.hoist), json!(new.hoist));
    put(
        "mentionable",
        json!(old.mentionable),
        json!(new.mentionable),
    );
    put(
        "permissions",
        json!(old.permissions),
        json!(new.permissions),
    );
    out
}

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
    let holders = mr_members::holders(ctx.tx, c, rec.role_id)?;
    let before = visibility::before(ctx, &holders)?;
    let channels = mr_roles::delete(ctx.tx, c, rec.role_id)?;
    mr_roles::close_gap(ctx.tx, c, rec.position)?;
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
