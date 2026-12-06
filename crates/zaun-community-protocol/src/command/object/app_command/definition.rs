//! An application command and its type (§8.14).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::option::CommandOption;
use crate::bits::Permissions;
use crate::ids::{BotId, CommandId};

/// `type` of a command: 1 `CHAT_INPUT` (a slash command), 2 `USER`, 3 `MESSAGE` (context
/// menus).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(try_from = "u8", into = "u8")]
pub enum CommandType {
    /// 1.
    #[default]
    ChatInput,
    /// 2: on a member.
    User,
    /// 3: on a message.
    Message,
}

impl TryFrom<u8> for CommandType {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        match v {
            1 => Ok(Self::ChatInput),
            2 => Ok(Self::User),
            3 => Ok(Self::Message),
            _ => Err(format!("unsupported command type {v}")),
        }
    }
}

impl From<CommandType> for u8 {
    fn from(t: CommandType) -> Self {
        t as Self + 1
    }
}

/// An application command (§8.14).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplicationCommand {
    /// Host-assigned; absent in `command.set`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<CommandId>,
    /// The bot that owns it: in `command.list` and `command.updated`, absent elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<BotId>,
    /// Slash, user or message command.
    #[serde(rename = "type", default)]
    pub kind: CommandType,
    /// The name.
    pub name: String,
    /// Localized names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_localizations: BTreeMap<String, String>,
    /// 1–100 scalars for slash commands; `""` for user and message commands.
    #[serde(default)]
    pub description: String,
    /// Localized descriptions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_localizations: BTreeMap<String, String>,
    /// Slash commands only, ≤ 25.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<CommandOption>,
    /// Bits the invoker needs in the channel; `"0"` is owner only; absent is everyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_member_permissions: Option<Permissions>,
}
