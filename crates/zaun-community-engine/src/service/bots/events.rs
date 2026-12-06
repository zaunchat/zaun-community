//! What every member hears about bots, and the grant check.

use zaun_community_protocol::command::object::Grants;
use zaun_community_protocol::event::{BotRemoved, CommandsUpdated, Event};
use zaun_community_protocol::ids::CommunityId;

use crate::bot_policy::BotPolicy;
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::service::bots::card::card;
use crate::service::{Audience, Ctx, ServiceError};

/// `bot.updated` with the card, to every admitted member.
pub(crate) fn announce(ctx: &mut Ctx<'_>, row: &BotRow) -> Result<(), ServiceError> {
    ctx.emit_member(
        &Audience::Admitted { except: None },
        &Event::BotUpdated(Box::new(card(row, ctx.host.bots.as_ref()))),
    )
}

/// `bot.removed`, to every admitted member.
pub(crate) fn announce_removed(ctx: &mut Ctx<'_>, row: &BotRow) -> Result<(), ServiceError> {
    let e = Event::BotRemoved(BotRemoved {
        bot_id: row.bot_id,
        member_id: row.member_id,
    });
    ctx.emit_member(&Audience::Admitted { except: None }, &e)
}

/// `command.updated` with the bot's stored commands, or `[]` when it does not run.
pub(crate) fn announce_commands(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    row: &BotRow,
    visible: bool,
) -> Result<(), ServiceError> {
    let commands = if visible {
        bots::commands_of(ctx.tx, c, row.bot_id)?
    } else {
        Vec::new()
    };
    let e = Event::CommandUpdated(CommandsUpdated {
        bot_id: row.bot_id,
        commands,
    });
    ctx.emit_member(&Audience::Admitted { except: None }, &e)
}

/// `grants` within the manifest's request and the operator's ceiling, else
/// `FORBIDDEN{reason:"ceiling"}`.
pub(crate) fn check_grants(
    grants: &Grants,
    request: &Grants,
    policy: &BotPolicy,
) -> Result<(), ServiceError> {
    if grants.within(request) && policy.allows(grants) {
        Ok(())
    } else {
        Err(zaun_community_protocol::envelope::ErrorBody::forbidden(
            None,
            Some(zaun_community_protocol::envelope::Reason::Ceiling),
        )
        .into())
    }
}
