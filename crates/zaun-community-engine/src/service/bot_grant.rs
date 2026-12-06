//! `bot.grant` (§8.13).

use serde_json::json;
use zaun_community_protocol::command::bot::Grant;
use zaun_community_protocol::command::object::{BotKind, BotSource, Grants, Manifest};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::CommunityId;

use super::card::{card_for, load_effect, manifest};
use super::events::{announce, check_grants};
use super::owner_community;
use super::source::check_policy;
use super::update::{activate, hosted, sync_member};
use crate::bot_policy::BotPolicy;
use crate::repo::bots::{self, BotRow};
use crate::service::{Ctx, Handled, ServiceError, ok};

/// `bot.grant`: new effective grants within the (waiting or running) manifest's request and
/// the ceiling; covering a waiting update's request activates it.
///
/// # Errors
/// `FORBIDDEN{ceiling}`, `FORBIDDEN` by `install_policy` when the waiting update it would
/// activate is no longer allowed, `NOT_FOUND`, `CONFLICT{invalid_state}`, `INTERNAL`.
pub(super) fn grant(ctx: &mut Ctx<'_>, policy: &BotPolicy, body: &Grant) -> Handled {
    let c = owner_community(ctx)?;
    let row = super::found(ctx, c, body.bot_id)?;
    if row.kind == BotKind::External {
        let row = grant_external(ctx, c, policy, row, body)?;
        return ok(&card_for(&row, Some(policy), true));
    }
    let row = hosted(ctx, c, body.bot_id)?;
    let grants = Grants {
        permissions: body.permissions.unwrap_or(row.grants.permissions),
        capabilities: body
            .capabilities
            .clone()
            .unwrap_or_else(|| row.grants.capabilities.clone()),
    };
    let row = apply_grant(ctx, c, policy, row, grants)?;
    ok(&card_for(&row, Some(policy), true))
}

/// New capabilities for an external bot (§8.13: its grants are visible and audited like a
/// hosted bot's): it has no manifest, so they are judged against the ceiling alone; its
/// permissions come from its roles, so `permissions` is refused.
///
/// # Errors
/// `BAD_REQUEST{field:"permissions"}`, `FORBIDDEN{ceiling}`, `INTERNAL`.
fn grant_external(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    policy: &BotPolicy,
    mut row: BotRow,
    body: &Grant,
) -> Result<BotRow, ServiceError> {
    if body.permissions.is_some() {
        return Err(ErrorBody::bad_request(Some("permissions")).into());
    }
    let grants = Grants {
        permissions: row.grants.permissions,
        capabilities: body
            .capabilities
            .clone()
            .unwrap_or_else(|| row.grants.capabilities.clone()),
    };
    if !policy.allows(&grants) {
        return Err(ErrorBody::forbidden(None, Some(Reason::Ceiling)).into());
    }
    let old = std::mem::replace(&mut row.grants, grants);
    row.granted_at = ctx.now_ms;
    bots::save(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    ctx.audit(
        "bot.grant",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"grants": [old, row.grants]}),
    )?;
    Ok(row)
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
            .is_some_and(|m| policy.cap(&m.request()).within(&grants));
    if activates {
        let source = row.pending_source.clone().unwrap_or_else(BotSource::direct);
        check_policy(policy, row.publisher, &source)?;
    }
    let old = row.grants.clone();
    row.grants = grants;
    row.granted_at = ctx.now_ms;
    if let (Some(m), Some(sha3), Some(json)) =
        (pending, row.pending_sha3, row.pending_manifest.clone())
        && policy.cap(&m.request()).within(&row.grants)
    {
        activate(&mut row, sha3, json, &m);
        row.updated_at = ctx.now_ms;
    }
    sync_member(ctx, c, &row)?;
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
