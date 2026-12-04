//! `command.set` and `command.list` (specification §8.14).

use serde::{Deserialize, Serialize};

use super::object::{ApplicationCommand, check_commands};
use super::{BodyError, Validate};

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
