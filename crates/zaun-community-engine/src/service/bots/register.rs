//! `bot.register` (§8.13): an existing member marked as an external bot.

use serde_json::json;
use zaun_community_protocol::command::bot::Register;
use zaun_community_protocol::command::object::{BotKind, BotState, Grants};
use zaun_community_protocol::ids::BotId;
use zaun_community_protocol::model::MembershipState;

use crate::prelude::*;
use crate::repo::bots::BotRow;
use crate::repo::{bots, communities, members};
use crate::service::bots::card::card;
use crate::service::bots::events::announce;
use crate::service::bots::shared::manager;
use crate::service::common::views;

/// `bot.register`: the owner or a bot manager marks an active member (not the owner) as an external bot.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT{invalid_state | already_installed}`, `INTERNAL`.
pub(crate) fn register(ctx: &mut Ctx<'_>, body: &Register) -> Handled {
    let m = manager(ctx)?;
    let c = m.community();
    let rec = members::get(ctx.tx, c, body.member_id)?.ok_or_else(ErrorBody::not_found)?;
    // Marking a member is acting on it: a manager marks only members below it, never itself.
    m.over(ctx, rec.member_id)?;
    let owner = communities::get(ctx.tx, c)?.and_then(|r| r.owner_member_id);
    if rec.state != MembershipState::Active || owner == Some(rec.member_id) || rec.bot_id.is_some()
    {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let name = body
        .name
        .clone()
        .or(rec.nickname.clone())
        .unwrap_or_default();
    if bots::app_installed(ctx.tx, c, &name)? {
        return Err(ErrorBody::conflict(Reason::AlreadyInstalled).into());
    }
    let bot_id = ctx.new_id(BotId::random)?;
    bots::mark_member(ctx.tx, c, rec.member_id, Some(bot_id))?;
    let row = BotRow {
        bot_id,
        member_id: rec.member_id,
        role_id: None,
        kind: BotKind::External,
        app_id: name.clone(),
        name,
        description: None,
        version: String::new(),
        publisher: None,
        signed: false,
        package_sha3: None,
        previous_sha3: None,
        pending_sha3: None,
        manifest: None,
        pending_manifest: None,
        grants: Grants::default(),
        state: BotState::Enabled,
        installed_at: ctx.now_ms,
        installed_by: ctx.actor().ok().map(Actor::id),
        updated_at: ctx.now_ms,
        granted_at: ctx.now_ms,
        source: None,
        pending_source: None,
    };
    bots::save(ctx.tx, c, &row)?;
    let updated = members::get(ctx.tx, c, rec.member_id)?.ok_or_else(ErrorBody::not_found)?;
    let object = views::member(ctx.tx, c, &updated, false)?;
    ctx.emit_live(
        Audience::Admitted { except: None },
        &Event::MemberUpdated(object),
    )?;
    announce(ctx, &row)?;
    ctx.audit(
        "bot.register",
        ("member", Some(rec.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"bot_id": bot_id}),
    )?;
    ok(&card(&row, ctx.host.bots.as_ref()))
}
