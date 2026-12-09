//! `bot.enable`, `bot.disable`, crash reports and moderation of a bot member (§8.13).

use serde_json::json;
use zaun_community_protocol::command::object::{BotKind, BotState};
use zaun_community_protocol::ids::BotId;

use crate::bot_policy::BotPolicy;
use crate::prelude::*;
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::service::bots::card::{card_for, load_effect, unload_effects};
use crate::service::bots::events::{announce, announce_commands};
use crate::service::bots::shared::{found, manager};
use zaun_community_protocol::command::bot::{LogKind, LogLevel};

/// `bot.enable` / `bot.disable`. Disabling stops a hosted bot, closes its connection and
/// hides its commands; enabling (also after a crash) brings both back.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `INTERNAL`.
pub(crate) fn set_enabled(ctx: &mut Ctx<'_>, policy: &BotPolicy, bot: BotId, on: bool) -> Handled {
    let m = manager(ctx)?;
    let c = m.community();
    let row = found(ctx, c, bot)?;
    m.over(ctx, row.member_id)?;
    let row = switch(ctx, c, policy, row, on)?;
    ok(&card_for(&row, Some(policy), true))
}

/// Enables or disables `row` (shared with the operator path).
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn switch(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    policy: &BotPolicy,
    mut row: BotRow,
    on: bool,
) -> Result<BotRow, ServiceError> {
    let was = bots::runs(&row) || (row.kind == BotKind::External && row.state == BotState::Enabled);
    row.state = match (on, row.pending_sha3.is_some()) {
        (false, _) => BotState::Disabled,
        (true, true) => BotState::PendingApproval,
        (true, false) => BotState::Enabled,
    };
    bots::save(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    if on != was {
        announce_commands(ctx, c, &row, on)?;
    }
    let action = if on { "bot.enable" } else { "bot.disable" };
    let by = if ctx.operator().is_some() {
        "the host operator"
    } else if ctx.actor().is_ok_and(|a| a.is_owner) {
        "the owner"
    } else {
        "a bot manager"
    };
    let (kind, level, text) = if on {
        (LogKind::Enabled, LogLevel::Info, format!("enabled by {by}"))
    } else {
        (
            LogKind::Disabled,
            LogLevel::Warn,
            format!("disabled by {by}"),
        )
    };
    crate::service::bots::logs::note(ctx, c, row.bot_id, kind, level, &text)?;
    ctx.audit(
        action,
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({}),
    )?;
    if on {
        if let Some(load) = load_effect(ctx.tx, c, &row, policy)? {
            ctx.changes.controls.push(load);
        }
    } else if row.kind == BotKind::Hosted {
        ctx.changes.controls.extend(unload_effects(&row));
    }
    Ok(row)
}

/// The runtime reported repeated crashes: `crashed`, stopped, announced and audited.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn crashed(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    mut row: BotRow,
) -> Result<(), ServiceError> {
    if row.state == BotState::Crashed {
        return Ok(());
    }
    row.state = BotState::Crashed;
    bots::save(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    announce_commands(ctx, c, &row, false)?;
    ctx.audit(
        "bot.crashed",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({}),
    )?;
    ctx.changes.controls.extend(unload_effects(&row));
    Ok(())
}

/// The host was upgraded (to `version`) since `row` crashed: it runs again, announced, with a
/// note in its log (ADR-0021 §5). A load failure under the old host becomes `crashed`, and the
/// upgrade that fixes it would otherwise leave it stopped. The caller loads it.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn revive(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    mut row: BotRow,
    version: &str,
) -> Result<(), ServiceError> {
    if row.state != BotState::Crashed || row.kind != BotKind::Hosted {
        return Ok(());
    }
    row.state = if row.pending_sha3.is_some() {
        BotState::PendingApproval
    } else {
        BotState::Enabled
    };
    bots::save(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    announce_commands(ctx, c, &row, true)?;
    let text = format!("started again: the host was upgraded to {version}");
    crate::service::bots::logs::note(ctx, c, row.bot_id, LogKind::Enabled, LogLevel::Info, &text)?;
    ctx.audit(
        "bot.enable",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({}),
    )?;
    Ok(())
}

/// A bot member was kicked or banned: a hosted bot is disabled and stopped.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn member_removed(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    m: MemberId,
) -> Result<(), ServiceError> {
    let Some(mut row) = bots::of_member(ctx.tx, c, m)? else {
        return Ok(());
    };
    if row.state == BotState::Disabled {
        return Ok(());
    }
    row.state = BotState::Disabled;
    bots::save(ctx.tx, c, &row)?;
    announce(ctx, &row)?;
    announce_commands(ctx, c, &row, false)?;
    if row.kind == BotKind::Hosted {
        ctx.changes.controls.extend(unload_effects(&row));
    }
    Ok(())
}
