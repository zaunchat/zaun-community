//! `bot.update` and `bot.grant` (§8.13).

use std::cmp::Ordering;

use serde_json::json;
use zaun_community_protocol::command::object::{BotKind, BotState, Manifest};
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{AttachmentId, BotId, CommunityId};
use zaun_community_protocol::signed::compare_versions;

use crate::bot_policy::BotPolicy;
use crate::repo::bots::{self, BotRow};
use crate::repo::{members, roles};
use crate::repo::{members::admin as mr_members, roles::admin as mr_roles};
use crate::service::bots::card::{card_for, load_effect};
use crate::service::bots::events::announce;
use crate::service::bots::package::from_attachment;
use crate::service::bots::{found, owner_community};
use crate::service::{Audience, Ctx, Handled, ServiceError, common::views, ok};

pub(crate) fn hosted(ctx: &Ctx<'_>, c: CommunityId, bot: BotId) -> Result<BotRow, ServiceError> {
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
pub(crate) fn update(
    ctx: &mut Ctx<'_>,
    policy: &BotPolicy,
    bot: BotId,
    package: AttachmentId,
) -> Handled {
    let c = owner_community(ctx)?;
    if ctx.operator().is_none() && !policy.allow_remote_install {
        return Err(ErrorBody::unsupported_feature("bots").into());
    }
    let row = hosted(ctx, c, bot)?;
    let p = from_attachment(ctx, c, package, policy.allow_unsigned)?;
    let row = apply_update(ctx, c, policy, row, p)?;
    ok(&card_for(&row, Some(policy), true))
}

/// Applies a verified update to `row` (shared with the operator path).
///
/// # Errors
/// As [`update`].
pub(crate) fn apply_update(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    policy: &BotPolicy,
    mut row: BotRow,
    p: crate::service::bots::Package,
) -> Result<BotRow, ServiceError> {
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
    // "Nothing beyond the current grants" is judged within the ceiling: what this host never
    // grants cannot be waited for.
    if policy.cap(&p.manifest.request()).within(&row.grants) {
        // A version asking for less keeps only what it asks for.
        row.grants = row.grants.intersect(&p.manifest.request());
        row.granted_at = ctx.now_ms;
        activate(&mut row, p.sha3, p.manifest_json, &p.manifest);
        sync_member(ctx, c, &row)?;
    } else {
        row.pending_sha3 = Some(p.sha3);
        row.pending_manifest = Some(p.manifest_json);
        if row.state == BotState::Enabled {
            row.state = BotState::PendingApproval;
        }
    }
    row.updated_at = ctx.now_ms;
    bots::save(ctx.tx, c, &row)?;
    crate::service::bots::card::prune_config(ctx.tx, c, &row)?;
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

/// Makes package `sha3` the running version; the old one is kept for rollback.
pub(crate) fn activate(row: &mut BotRow, sha3: [u8; 32], json: String, m: &Manifest) {
    row.previous_sha3 = row.package_sha3.replace(sha3);
    row.manifest = Some(json);
    row.version.clone_from(&m.version);
    row.name.clone_from(&m.name);
    row.description.clone_from(&m.description);
    row.pending_sha3 = None;
    row.pending_manifest = None;
    if row.state == BotState::PendingApproval {
        row.state = BotState::Enabled;
    }
}

/// The managed role carries `row`'s granted bits and name, and the bot member its name
/// (§8.13: both are named after the bot); every admitted member hears what changed.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn sync_member(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    row: &BotRow,
) -> Result<(), ServiceError> {
    let everyone = Audience::Admitted { except: None };
    if let Some(role_id) = row.role_id
        && let Some(mut role) = roles::get(ctx.tx, c, role_id)?
        && (role.permissions != row.grants.permissions || role.name != row.name)
    {
        role.permissions = row.grants.permissions;
        role.name.clone_from(&row.name);
        mr_roles::update(ctx.tx, c, &role)?;
        ctx.emit_member(&everyone, &Event::RoleUpdated(views::role(&role)))?;
    }
    if let Some(member) = members::get(ctx.tx, c, row.member_id)?
        && member.nickname.as_deref() != Some(row.name.as_str())
    {
        mr_members::set_nickname(ctx.tx, c, row.member_id, &row.name)?;
        let updated = members::get(ctx.tx, c, row.member_id)?
            .ok_or_else(|| ServiceError::Internal("bot member vanished".into()))?;
        let object = views::member(ctx.tx, c, &updated, false)?;
        ctx.emit_live(everyone, &Event::MemberUpdated(object))?;
    }
    Ok(())
}
