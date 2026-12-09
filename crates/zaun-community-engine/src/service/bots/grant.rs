//! `bot.grant` (§8.13).

use serde_json::json;
use zaun_community_protocol::command::bot::Grant;
use zaun_community_protocol::command::object::{BotKind, BotSource, Grants, Manifest};

use crate::bot_policy::BotPolicy;
use crate::prelude::*;
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::service::bots::card::{card_for, load_effect, manifest};
use crate::service::bots::events::{announce, check_grants};
use crate::service::bots::shared::{Manager, manager};
use crate::service::bots::source::check_policy;
use crate::service::bots::update::{activate, hosted, sync_member};

/// `bot.grant`: new effective grants within the (waiting or running) manifest's request and
/// the ceiling; covering a waiting update's request activates it.
///
/// # Errors
/// `FORBIDDEN{ceiling}`, `FORBIDDEN{missing | hierarchy}` for a manager granting beyond what it
/// may (H3, H5, H6, owner-granted capabilities), `FORBIDDEN` by `install_policy` when the waiting update it would
/// activate is no longer allowed, `NOT_FOUND`, `CONFLICT{invalid_state}`, `INTERNAL`.
pub(crate) fn grant(ctx: &mut Ctx<'_>, policy: &BotPolicy, body: &Grant) -> Handled {
    let m = manager(ctx)?;
    let c = m.community();
    let row = crate::service::bots::shared::found(ctx, c, body.bot_id)?;
    m.over(ctx, row.member_id)?;
    if row.kind == BotKind::External {
        let row = grant_external(ctx, &m, policy, row, body)?;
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
    m.may_grant(ctx, &row.grants, &grants)?;
    let row = apply_grant(ctx, c, policy, row, grants)?;
    ok(&card_for(&row, Some(policy), true))
}

/// New capabilities for an external bot (§8.13: its grants are visible and audited like a
/// hosted bot's): it has no manifest, so they are judged against the ceiling alone; its
/// permissions come from its roles, so `permissions` is refused.
///
/// # Errors
/// `BAD_REQUEST{field:"permissions"}`, `BAD_REQUEST{field:"capabilities.review"}`,
/// `FORBIDDEN{ceiling}`, `INTERNAL`.
fn grant_external(
    ctx: &mut Ctx<'_>,
    m: &Manager,
    policy: &BotPolicy,
    mut row: BotRow,
    body: &Grant,
) -> Result<BotRow, ServiceError> {
    if body.permissions.is_some() {
        return Err(ErrorBody::bad_request(Some("permissions")).into());
    }
    // Review is for hosted bots only: the host holds a post for a bot it runs (§8.13
    // "Review").
    if body.capabilities.as_ref().is_some_and(|c| c.review) {
        return Err(ErrorBody::bad_request(Some("capabilities.review")).into());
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
    m.may_grant(ctx, &row.grants, &grants)?;
    let c = m.community();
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
    crate::service::bots::card::prune_config(ctx.tx, c, &row)?;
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
