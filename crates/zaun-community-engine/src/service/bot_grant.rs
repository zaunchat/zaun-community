//! `bot.grant` (§8.13).

use serde_json::json;
use zaun_community_protocol::command::bot::Grant;
use zaun_community_protocol::command::object::{BotSource, Grants, Manifest};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::CommunityId;

use super::card::{card_for, load_effect, manifest};
use super::events::{announce, check_grants};
use super::owner_community;
use super::source::check_policy;
use super::update::{activate, hosted};
use crate::bot_policy::BotPolicy;
use crate::repo::bots::{self, BotRow};
use crate::repo::roles;
use crate::service::member::mr_roles;
use crate::service::{Audience, Ctx, Handled, ServiceError, ok, views};

/// `bot.grant`: new effective grants within the (waiting or running) manifest's request and
/// the ceiling; covering a waiting update's request activates it.
///
/// # Errors
/// `FORBIDDEN{ceiling}`, `FORBIDDEN` by `install_policy` when the waiting update it would
/// activate is no longer allowed, `NOT_FOUND`, `CONFLICT{invalid_state}`, `INTERNAL`.
pub(super) fn grant(ctx: &mut Ctx<'_>, policy: &BotPolicy, body: &Grant) -> Handled {
    let c = owner_community(ctx)?;
    let row = hosted(ctx, c, body.bot_id)?;
    let grants = Grants {
        permissions: body.permissions.unwrap_or(row.grants.permissions),
        capabilities: body
            .capabilities
            .clone()
            .unwrap_or_else(|| row.grants.capabilities.clone()),
    };
    let row = apply_grant(ctx, c, policy, row, grants)?;
    ok(&card_for(&row, true))
}

/// Applies new grants (shared with the operator path).
///
/// # Errors
/// As [`grant`].
pub(crate) fn apply_grant(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    policy: &BotPolicy,
    mut row: BotRow,
    grants: Grants,
) -> Result<BotRow, ServiceError> {
    let pending: Option<Manifest> = row
        .pending_manifest
        .as_deref()
        .and_then(|m| serde_json::from_str(m).ok());
    let request = pending
        .as_ref()
        .or(manifest(&row).as_ref())
        .map(Manifest::request)
        .unwrap_or_default();
    check_grants(&grants, &request, policy)?;
    // Grants that activate a waiting update: the policy may have changed while it waited, so
    // it is checked again before anything changes.
    let activates = row.pending_sha3.is_some()
        && pending
            .as_ref()
            .is_some_and(|m| policy.needed(&m.request()).within(&grants));
    if activates {
        let source = row.pending_source.clone().unwrap_or_else(BotSource::direct);
        check_policy(policy, row.publisher, &source)?;
    }
    if let Some(role_id) = row.role_id
        && let Some(mut role) = roles::get(ctx.tx, c, role_id)?
        && role.permissions != grants.permissions
    {
        role.permissions = grants.permissions;
        mr_roles::update(ctx.tx, c, &role)?;
        ctx.emit_member(
            &Audience::Admitted { except: None },
            &Event::RoleUpdated(views::role(&role)),
        )?;
    }
    let old = row.grants.clone();
    row.grants = grants;
    row.granted_at = ctx.now_ms;
    if let (Some(m), Some(sha3), Some(json)) =
        (pending, row.pending_sha3, row.pending_manifest.clone())
        && policy.needed(&m.request()).within(&row.grants)
    {
        activate(&mut row, sha3, json, &m);
        row.updated_at = ctx.now_ms;
    }
    bots::save(ctx.tx, c, &row)?;
    super::card::prune_config(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    ctx.audit(
        "bot.grant",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"grants": [old, row.grants]}),
    )?;
    if let Some(load) = load_effect(ctx.tx, c, &row, policy)? {
        ctx.changes.controls.push(load);
    }
    Ok(row)
}
