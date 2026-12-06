//! `bot.remove` (§8.13).

use serde_json::json;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::event::{Event, MemberLeft, RoleDeleted};
use zaun_community_protocol::ids::{BotId, CommunityId};

use crate::bot_policy::BotEffect;
use crate::repo::bots::{self, BotRow};
use crate::repo::members::state as member_state;
use crate::repo::roles::admin as mr_roles;
use crate::service::bots::card::unload_effects;
use crate::service::bots::events::{announce_commands, announce_removed};
use crate::service::bots::{found, owner_community};
use crate::service::{Audience, Ctx, Handled, ServiceError, ok};

/// `bot.remove`: the member leaves (its messages stay), the managed role and commands go, and
/// with `delete_data` the packages and the bot's storage too.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `INTERNAL`.
pub(crate) fn remove(ctx: &mut Ctx<'_>, bot: BotId, delete_data: bool) -> Handled {
    let c = owner_community(ctx)?;
    let row = found(ctx, c, bot)?;
    remove_row(ctx, c, &row, delete_data)?;
    ok(&Empty {})
}

/// Removes `row` (shared with the operator path).
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn remove_row(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    row: &BotRow,
    delete_data: bool,
) -> Result<(), ServiceError> {
    announce_commands(ctx, c, row, false)?;
    bots::delete(ctx.tx, c, row.bot_id)?;
    bots::mark_member(ctx.tx, c, row.member_id, None)?;
    if let Some(role) = row.role_id {
        mr_roles::delete(ctx.tx, c, role)?;
        ctx.emit_member(
            &Audience::Admitted { except: None },
            &Event::RoleDeleted(RoleDeleted { role_id: role }),
        )?;
    }
    if row.kind == zaun_community_protocol::command::object::BotKind::Hosted {
        member_state::leave(ctx.tx, c, row.member_id, ctx.now_ms)?;
        ctx.emit_live(
            Audience::Admitted { except: None },
            &Event::MemberLeft(MemberLeft {
                member_id: row.member_id,
            }),
        )?;
        ctx.changes.controls.extend(unload_effects(row));
        if delete_data {
            ctx.changes
                .controls
                .push(crate::transport::Control::Bot(BotEffect::DeleteData {
                    bot_id: row.bot_id,
                }));
        }
    }
    if delete_data {
        for sha3 in [row.package_sha3, row.previous_sha3, row.pending_sha3]
            .into_iter()
            .flatten()
        {
            bots::delete_package_if_unused(ctx.tx, c, sha3)?;
        }
    }
    announce_removed(ctx, row)?;
    ctx.audit(
        "bot.remove",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({"app_id": row.app_id}),
    )?;
    Ok(())
}
