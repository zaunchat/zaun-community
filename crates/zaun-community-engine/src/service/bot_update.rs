//! `bot.update` and `bot.grant` (§8.13).

use std::cmp::Ordering;

use serde_json::json;
use zaun_community_protocol::command::bot::Update;
use zaun_community_protocol::command::object::{BotKind, BotSource, BotState, Manifest};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::{BotId, CommunityId};
use zaun_community_protocol::signed::compare_versions;

use super::card::{card_for, load_effect};
use super::events::announce;
use super::pkg::from_attachment;
use super::source::{app_source, check_install_policy};
use super::{found, owner_community};
use crate::bot_policy::BotPolicy;
use crate::repo::bots::{self, BotRow};
use crate::service::{Ctx, Handled, ServiceError, ok};

pub(super) fn hosted(ctx: &Ctx<'_>, c: CommunityId, bot: BotId) -> Result<BotRow, ServiceError> {
    let row = found(ctx, c, bot)?;
    if row.kind == BotKind::Hosted {
        Ok(row)
    } else {
        Err(ErrorBody::conflict(Reason::InvalidState).into())
    }
}

/// `bot.update`: same app and publisher, a higher version. Within the current grants it
/// replaces the running version; asking for more it waits (`pending_approval`).
///
/// # Errors
/// `FORBIDDEN{publisher}`, `CONFLICT{stale_revision | invalid_state}`, the package's errors.
pub(super) fn update(ctx: &mut Ctx<'_>, policy: &BotPolicy, body: &Update) -> Handled {
    let c = owner_community(ctx)?;
    if ctx.operator().is_none() && !policy.allow_remote_install {
        return Err(ErrorBody::unsupported_feature("bots").into());
    }
    let row = hosted(ctx, c, body.bot_id)?;
    let p = from_attachment(ctx, c, body.package, policy.allow_unsigned)?;
    let source = app_source(ctx, c, body.source.as_ref(), &p)?;
    let row = apply_update(ctx, c, policy, row, p, source)?;
    ok(&card_for(&row, true))
}

/// Applies a verified update to `row` (shared with the operator path). `source` describes the
/// new package: it replaces the bot's source when the update runs, and waits with it in
/// `pending_approval`.
///
/// # Errors
/// As [`update`], and `FORBIDDEN` by `install_policy`.
pub(crate) fn apply_update(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    policy: &BotPolicy,
    mut row: BotRow,
    p: super::Package,
    source: BotSource,
) -> Result<BotRow, ServiceError> {
    check_install_policy(policy, &p, &source)?;
    if p.manifest.app_id != row.app_id || p.publisher != row.publisher {
        return Err(ErrorBody::forbidden(None, Some(Reason::Publisher)).into());
    }
    if compare_versions(&p.manifest.version, &row.version) != Some(Ordering::Greater) {
        return Err(ErrorBody::conflict(Reason::StaleRevision).into());
    }
    bots::put_package(ctx.tx, c, p.sha3, &p.bytes, ctx.now_ms)?;
    let stale = row.pending_sha3.take();
    let older = row.previous_sha3;
    row.pending_manifest = None;
    row.pending_source = Some(source);
    if policy.needed(&p.manifest.request()).within(&row.grants) {
        activate(&mut row, p.sha3, p.manifest_json, &p.manifest);
    } else {
        row.pending_sha3 = Some(p.sha3);
        row.pending_manifest = Some(p.manifest_json);
        if row.state == BotState::Enabled {
            row.state = BotState::PendingApproval;
        }
    }
    row.updated_at = ctx.now_ms;
    bots::save(ctx.tx, c, &row)?;
    super::card::prune_config(ctx.tx, c, &row)?;
    for old in [stale, older.filter(|o| row.previous_sha3 != Some(*o))]
        .into_iter()
        .flatten()
    {
        bots::delete_package_if_unused(ctx.tx, c, old)?;
    }
    announce(ctx, &row)?;
    ctx.audit(
        "bot.update",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"version": p.manifest.version}),
    )?;
    if let Some(load) = load_effect(ctx.tx, c, &row, policy)? {
        ctx.changes.controls.push(load);
    }
    Ok(row)
}

/// Makes package `sha3` the running version, with the source that waited with it; the old
/// one is kept for rollback.
pub(super) fn activate(row: &mut BotRow, sha3: [u8; 32], json: String, m: &Manifest) {
    row.previous_sha3 = row.package_sha3.replace(sha3);
    row.source = row.pending_source.take();
    row.manifest = Some(json);
    row.version.clone_from(&m.version);
    row.description.clone_from(&m.description);
    row.pending_sha3 = None;
    row.pending_manifest = None;
    if row.state == BotState::PendingApproval {
        row.state = BotState::Enabled;
    }
}
