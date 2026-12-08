//! Interactions of types 2 and 4: the command, its target and option values, checked against
//! the stored definition (§8.14).

use zaun_community_protocol::command::object::{
    CommandOption, CommandType, InteractionData, OptionType, OptionValue,
};
use zaun_community_protocol::ids::CommandId;
use zaun_community_protocol::permissions::Resolved as Perms;

use crate::prelude::*;
use crate::repo::{app_commands, command_permissions, interactions};
use crate::service::interactions::create::Prepared;
use crate::service::interactions::entities::Lookup;
use crate::service::interactions::permissions::Usage;

/// What the invoker sent.
pub(crate) struct Request<'b> {
    pub command_id: CommandId,
    pub given: &'b [OptionValue],
    pub target_id: Option<&'b str>,
    pub autocomplete: bool,
}

fn bad(field: &str) -> ServiceError {
    ErrorBody::bad_request(Some(field)).into()
}

/// Checks a command interaction and resolves what it names.
pub(crate) fn command(
    ctx: &Ctx<'_>,
    invoker: &Actor,
    view: &ChannelView,
    chp: &Perms,
    req: &Request<'_>,
) -> Result<Prepared, ServiceError> {
    let c = invoker.community;
    let def = app_commands::get(ctx.tx, c, req.command_id)?.ok_or_else(ErrorBody::not_found)?;
    let bot_id = def.bot_id.ok_or_else(ErrorBody::not_found)?;
    let bot = interactions::bot(ctx.tx, c, bot_id)?
        .filter(interactions::BotRow::enabled)
        .ok_or_else(ErrorBody::not_found)?;
    let usage = Usage {
        invoker,
        here: chp,
        community: &invoker.resolver(ctx.now_ms).community(),
        channel: Some(view.rec.channel_id),
    };
    let own = command_permissions::get(ctx.tx, c, bot_id, Some(req.command_id))?;
    let bot_wide = command_permissions::get(ctx.tx, c, bot_id, None)?;
    usage
        .check(&def, &own, &bot_wide)
        .map_err(super::permissions::Refused::error)?;
    if req.autocomplete && def.kind != CommandType::ChatInput {
        return Err(bad("type"));
    }
    let mut lookup = Lookup::new(ctx, invoker);
    let target = match (def.kind, req.target_id) {
        (CommandType::ChatInput, None) => None,
        (CommandType::User, Some(t)) => Some(lookup.member(t, "target_id")?.to_b64()),
        (CommandType::Message, Some(t)) => Some(
            lookup
                .message(t, view, bot.member_id, "target_id")?
                .message_id
                .to_b64(),
        ),
        _ => return Err(bad("target_id")),
    };
    walk(&mut lookup, view, &def.options, req.given, req.autocomplete)?;
    Ok(Prepared {
        data: InteractionData::Command {
            command_id: req.command_id,
            name: def.name.clone(),
            kind: def.kind,
            options: req.given.to_vec(),
            resolved: lookup.resolved,
            target_id: target,
        },
        bot,
        name: Some(def.name),
        message: None,
        message_id: None,
    })
}

fn is_sub(kind: OptionType) -> bool {
    matches!(kind, OptionType::SubCommand | OptionType::SubCommandGroup)
}

/// One level of options: a subcommand path, or values.
fn walk(
    lookup: &mut Lookup<'_, '_>,
    view: &ChannelView,
    defs: &[CommandOption],
    given: &[OptionValue],
    autocomplete: bool,
) -> Result<(), ServiceError> {
    if defs.iter().any(|d| is_sub(d.kind)) {
        let [one] = given else {
            return Err(bad("options"));
        };
        let def = defs
            .iter()
            .find(|d| d.name == one.name && d.kind == one.kind)
            .ok_or_else(|| bad("options"))?;
        if one.value.is_some() || one.focused {
            return Err(bad("options"));
        }
        return walk(lookup, view, &def.options, &one.options, autocomplete);
    }
    for g in given {
        let def = defs
            .iter()
            .find(|d| d.name == g.name && d.kind == g.kind)
            .ok_or_else(|| bad("options"))?;
        if !g.options.is_empty() || (g.focused && !(autocomplete && def.autocomplete)) {
            return Err(bad("options"));
        }
        if !g.focused {
            crate::service::interactions::option_values::check(lookup, view, def, g)?;
        }
    }
    let present = |d: &CommandOption| given.iter().any(|g| g.name == d.name);
    if !autocomplete && defs.iter().any(|d| d.required && !present(d)) {
        return Err(bad("options"));
    }
    Ok(())
}
