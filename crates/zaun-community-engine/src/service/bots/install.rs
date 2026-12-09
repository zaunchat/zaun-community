//! `bot.install` (§8.13), and the install of verified package bytes the operator path shares.

use serde_json::json;
use zaun_community_protocol::command::bot::{GrantChoice, Install, chosen};
use zaun_community_protocol::command::object::{BotKind, BotSource, BotState, Grants};
use zaun_community_protocol::ids::BotId;
use zaun_community_protocol::limits::BOTS_PER_COMMUNITY;

use crate::bot_policy::BotPolicy;
use crate::prelude::*;
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::service::bots::card::{card, load_effect};
use crate::service::bots::events::{announce, check_grants};
use crate::service::bots::member::{insert_member, managed_role, welcome};
use crate::service::bots::package::{Package, from_attachment};
use crate::service::bots::shared::{Manager, manager};
use crate::service::bots::source::{app_source, check_install_policy};

/// `bot.install`: the owner or a bot manager; the host allows installs over the protocol.
///
/// # Errors
/// `FORBIDDEN`, `UNSUPPORTED_FEATURE{bots}`, the package's errors, `CONFLICT`, `INTERNAL`.
pub(crate) fn install(ctx: &mut Ctx<'_>, policy: &BotPolicy, body: &Install) -> Handled {
    let m = manager(ctx)?;
    let c = m.community();
    if ctx.operator().is_none() && !policy.allow_remote_install {
        return Err(ErrorBody::unsupported_feature("bots").into());
    }
    m.place(ctx, body.role_position)?;
    let package = from_attachment(ctx, c, body.package, policy.allow_unsigned)?;
    let source = app_source(ctx, c, body.source.as_ref(), &package)?;
    let row = install_package(
        ctx,
        &m,
        policy,
        package,
        source,
        body.grants.as_ref(),
        body.role_position,
    )?;
    ok(&card(&row, Some(policy)))
}

/// Installs a verified package in `by`'s community, within what `by` may grant, with the source the host decided: the
/// member, its managed role, the row, the events and the load effect.
///
/// # Errors
/// `FORBIDDEN` by `install_policy`, `CONFLICT{already_installed | limit_reached}`,
/// `FORBIDDEN{ceiling}`, `INTERNAL`.
pub(crate) fn install_package(
    ctx: &mut Ctx<'_>,
    by: &Manager,
    policy: &BotPolicy,
    package: Package,
    source: BotSource,
    choice: Option<&GrantChoice>,
    role_position: Option<u32>,
) -> Result<BotRow, ServiceError> {
    let c = by.community();
    check_install_policy(policy, &package, &source)?;
    let m = &package.manifest;
    if bots::app_installed(ctx.tx, c, &m.app_id)? {
        return Err(ErrorBody::conflict(Reason::AlreadyInstalled).into());
    }
    if bots::list(ctx.tx, c)?.len() >= policy.max_bots.min(BOTS_PER_COMMUNITY) {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let request = m.request();
    let mut grants = chosen(choice, &request);
    if choice.is_none() {
        // The defaults are everything the manifest asks for within the ceiling (§8.13), so a
        // manifest asking for what this host never grants still installs, with less; for a
        // bot manager, also within what it may hand out (the owner can widen them later).
        grants = by.narrow(policy.cap(&grants));
    }
    check_grants(&grants, &request, policy)?;
    by.may_grant(ctx, &Grants::default(), &grants)?;
    let bot_id = ctx.new_id(BotId::random)?;
    let (member_id, secret) = insert_member(ctx, c, bot_id, &m.name)?;
    let role_id = managed_role(
        ctx,
        c,
        bot_id,
        member_id,
        &m.name,
        grants.permissions,
        role_position,
    )?;
    bots::put_package(ctx.tx, c, package.sha3, &package.bytes, ctx.now_ms)?;
    let row = BotRow {
        bot_id,
        member_id,
        role_id: Some(role_id),
        kind: BotKind::Hosted,
        app_id: m.app_id.clone(),
        name: m.name.clone(),
        description: m.description.clone(),
        version: m.version.clone(),
        publisher: package.publisher,
        signed: package.publisher.is_some(),
        package_sha3: Some(package.sha3),
        previous_sha3: None,
        pending_sha3: None,
        manifest: Some(package.manifest_json.clone()),
        pending_manifest: None,
        grants,
        state: BotState::Enabled,
        installed_at: ctx.now_ms,
        installed_by: ctx.actor().ok().map(Actor::id),
        updated_at: ctx.now_ms,
        granted_at: ctx.now_ms,
        source: Some(source),
        pending_source: None,
    };
    bots::save(ctx.tx, c, &row)?;
    bots::set_secret(ctx.tx, c, bot_id, &secret)?;
    welcome(ctx, c, member_id)?;
    announce(ctx, &row)?;
    ctx.audit(
        "bot.install",
        ("member", Some(member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"app_id": row.app_id, "version": row.version, "permissions": row.grants.permissions}),
    )?;
    if let Some(load) = load_effect(ctx.tx, c, &row, policy)? {
        ctx.changes.controls.push(load);
    }
    Ok(row)
}
