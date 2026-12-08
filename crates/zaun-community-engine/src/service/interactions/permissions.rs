//! Command permissions (specification §8.14 "Command permissions"): `command.permissions.get`
//! and `.update`, and who may use a command, which `interaction.create` and `command.list`
//! both ask.
//!
//! A member may use a command when both hold:
//! - the command's `default_member_permissions` (the bot's own requirement; the owner passes),
//!   in the channel's permissions, or the community's for a list without a channel;
//! - the overrides, the command's own when it has any, else the bot-wide ones, unless the
//!   member is the owner or holds `MANAGE_COMMUNITY` (`ADMINISTRATOR` holds every bit), who
//!   bypass them. Overrides only narrow: an allow never lifts the bot's own requirement.

use serde_json::json;
use zaun_community_protocol::command::app::{PermissionsGet, PermissionsList};
use zaun_community_protocol::command::object::{
    ApplicationCommand, CommandOverride, CommandPermissions, CommandTarget, applicable,
    overrides_allow,
};
use zaun_community_protocol::event::CommandsUpdated;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::Resolved as Perms;

use crate::prelude::*;
use crate::repo::{app_commands, channels, command_permissions, interactions, members, roles};

/// Why a member may not use a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It lacks bits of `default_member_permissions` (these, possibly none for `"0"`).
    Missing(Permissions),
    /// The overrides deny it.
    Overrides,
}

impl Refused {
    /// `FORBIDDEN`, as every refused interaction (`missing` names the bits it lacks).
    pub(crate) fn error(self) -> ServiceError {
        match self {
            Self::Missing(bits) => ErrorBody::forbidden(Some(bits.bits()), None).into(),
            Self::Overrides => ErrorBody::forbidden(None, None).into(),
        }
    }
}

/// What decides whether `invoker` may use commands: its permissions where it uses them (`chp`
/// in a channel, else `cp`), its community permissions, and the channel.
pub(crate) struct Usage<'a> {
    pub invoker: &'a Actor,
    pub here: &'a Perms,
    pub community: &'a Perms,
    pub channel: Option<ChannelId>,
}

impl Usage<'_> {
    /// Whether the invoker may use `def` under `own` (its overrides) and `bot_wide`.
    pub(crate) fn check(
        &self,
        def: &ApplicationCommand,
        own: &[CommandOverride],
        bot_wide: &[CommandOverride],
    ) -> Result<(), Refused> {
        let owner = self.invoker.is_owner;
        if let Some(bits) = def.default_member_permissions
            && !owner
            && (bits.is_empty() || !self.here.effective.contains(bits & Permissions::KNOWN))
        {
            return Err(Refused::Missing(bits & !self.here.effective));
        }
        if owner
            || self
                .community
                .effective
                .contains(Permissions::MANAGE_COMMUNITY)
        {
            return Ok(());
        }
        let roles: Vec<RoleId> = self.invoker.roles.iter().map(|r| r.id).collect();
        let list = applicable(own, bot_wide);
        if overrides_allow(list, self.invoker.member.member_id, &roles, self.channel) {
            Ok(())
        } else {
            Err(Refused::Overrides)
        }
    }
}

/// `command.permissions.get`: every override list of a bot. `MANAGE_COMMUNITY`.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `INTERNAL`.
pub(crate) fn get(ctx: &mut Ctx<'_>, body: &PermissionsGet) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    interactions::bot(ctx.tx, c, body.bot_id)?.ok_or_else(ErrorBody::not_found)?;
    let permissions = command_permissions::of_bot(ctx.tx, c, body.bot_id)?;
    ok(&PermissionsList {
        bot_id: body.bot_id,
        permissions,
    })
}

/// `command.permissions.update`: replaces one command's overrides, or the bot's defaults.
/// `MANAGE_COMMUNITY`, and `MANAGE_ROLES` too when the old or the new list names a role.
/// Every target must exist (`@everyone` and "all channels" always do). Managers hear
/// `command.permissions_updated`; while the bot runs, members hear `command.updated` again
/// so their clients list their commands anew. Audited.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND` (bot, or a command of another bot), `BAD_REQUEST{field:
/// "overrides.id"}`, `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &CommandPermissions) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let bot = interactions::bot(ctx.tx, c, body.bot_id)?.ok_or_else(ErrorBody::not_found)?;
    if let Some(id) = body.command_id {
        app_commands::get(ctx.tx, c, id)?
            .filter(|d| d.bot_id == Some(body.bot_id))
            .ok_or_else(ErrorBody::not_found)?;
    }
    let old = command_permissions::get(ctx.tx, c, body.bot_id, body.command_id)?;
    let names_role =
        |l: &[CommandOverride]| l.iter().any(|o| matches!(o.target, CommandTarget::Role(_)));
    if names_role(&old) || names_role(&body.overrides) {
        ctx.require(None, false, Permissions::MANAGE_ROLES)?;
    }
    for o in &body.overrides {
        let exists = match o.target {
            CommandTarget::Role(r) => r.is_everyone() || roles::get(ctx.tx, c, r)?.is_some(),
            CommandTarget::Member(m) => members::get(ctx.tx, c, m)?.is_some(),
            CommandTarget::Channel(ch) => ch.is_all() || channels::get(ctx.tx, c, ch)?.is_some(),
        };
        if !exists {
            return Err(ErrorBody::bad_request(Some("overrides.id")).into());
        }
    }
    command_permissions::set(
        ctx.tx,
        c,
        body.bot_id,
        body.command_id,
        &body.overrides,
        ctx.now_ms,
    )?;
    let stored = CommandPermissions {
        bot_id: body.bot_id,
        command_id: body.command_id,
        overrides: body.overrides.clone(),
    };
    if old != body.overrides {
        let event = Event::CommandPermissionsUpdated(stored.clone());
        ctx.emit_member(&Audience::Permission(Permissions::MANAGE_COMMUNITY), &event)?;
        if bot.enabled() {
            let event = Event::CommandUpdated(CommandsUpdated {
                bot_id: body.bot_id,
                commands: app_commands::of_bot(ctx.tx, c, body.bot_id)?,
            });
            ctx.emit_member(&Audience::Admitted { except: None }, &event)?;
        }
        ctx.audit(
            "command.permissions_update",
            ("member", Some(bot.member_id.as_bytes().to_vec())),
            None,
            None,
            &json!({
                "command_id": [body.command_id, body.command_id],
                "overrides": [old, body.overrides],
            }),
        )?;
    }
    ok(&stored)
}
