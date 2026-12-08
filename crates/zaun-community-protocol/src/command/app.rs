//! `command.set`, `command.list` and the command permissions, `command.permissions.get` and
//! `command.permissions.update` (specification §8.14).

use serde::{Deserialize, Serialize};

use super::object::{ApplicationCommand, CommandPermissions, check_commands, check_overrides};
use super::{BodyError, Validate};
use crate::ids::BotId;

/// `command.set`: a bot replaces its whole command list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Set {
    /// Without ids; names keep their `command_id`.
    pub commands: Vec<ApplicationCommand>,
}

/// `command.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

/// Response of both: commands with ids (and `bot_id` in `command.list`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Commands {
    /// The commands.
    pub commands: Vec<ApplicationCommand>,
}

impl Validate for Set {
    fn validate(&self) -> Result<(), BodyError> {
        if self
            .commands
            .iter()
            .any(|c| c.command_id.is_some() || c.bot_id.is_some())
        {
            return Err(BodyError::bad(
                "commands.command_id",
                "is assigned by the host",
            ));
        }
        check_commands(&self.commands)
    }
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `command.permissions.get`: every override list of one bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionsGet {
    /// The bot.
    pub bot_id: BotId,
}

/// `command.permissions.update`: replaces one command's overrides, or (`command_id: null`)
/// the bot-wide defaults. The response is the stored list.
pub type PermissionsUpdate = CommandPermissions;

/// Response of `command.permissions.get`: the bot-wide defaults (`command_id: null`) first
/// when set, then each command that has overrides; lists without overrides are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionsList {
    /// The bot.
    pub bot_id: BotId,
    /// Its override lists.
    pub permissions: Vec<CommandPermissions>,
}

impl Validate for PermissionsGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for CommandPermissions {
    fn validate(&self) -> Result<(), BodyError> {
        check_overrides(&self.overrides)
    }
}
