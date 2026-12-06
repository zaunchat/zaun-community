//! Application commands of bots (specification §8.14), in Discord's shapes.

mod check;

pub use check::{check_answer_choice, check_commands};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::bits::Permissions;
use crate::ids::{BotId, CommandId};
use crate::model::ChannelKind;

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

/// `type` of an option (Discord's numbers 1–11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum OptionType {
    /// 1.
    SubCommand,
    /// 2.
    SubCommandGroup,
    /// 3.
    String,
    /// 4: |x| < 2^53.
    Integer,
    /// 5.
    Boolean,
    /// 6: a member.
    User,
    /// 7.
    Channel,
    /// 8.
    Role,
    /// 9: a member or a role.
    Mentionable,
    /// 10: a double.
    Number,
    /// 11: an attachment the invoker uploaded.
    Attachment,
}

impl TryFrom<u8> for OptionType {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        use OptionType::{
            Attachment, Boolean, Channel, Integer, Mentionable, Number, Role, String as S,
            SubCommand, SubCommandGroup, User,
        };
        const ALL: [OptionType; 11] = [
            SubCommand,
            SubCommandGroup,
            S,
            Integer,
            Boolean,
            User,
            Channel,
            Role,
            Mentionable,
            Number,
            Attachment,
        ];
        usize::from(v)
            .checked_sub(1)
            .and_then(|i| ALL.get(i).copied())
            .ok_or_else(|| format!("unsupported option type {v}"))
    }
}

impl From<OptionType> for u8 {
    fn from(t: OptionType) -> Self {
        t as Self + 1
    }
}

/// A choice `value`: a string or a number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChoiceValue {
    /// For `STRING` options.
    String(String),
    /// For `INTEGER` and `NUMBER` options.
    Number(f64),
}

/// A predefined choice of an option, or an autocomplete result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// 1–100 scalars.
    pub name: String,
    /// Localized names by BCP 47 tag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_localizations: BTreeMap<String, String>,
    /// What the bot receives.
    pub value: ChoiceValue,
}

/// An option of a command or subcommand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandOption {
    /// The kind of value.
    #[serde(rename = "type")]
    pub kind: OptionType,
    /// 1–32, Discord's name pattern.
    pub name: String,
    /// Localized names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_localizations: BTreeMap<String, String>,
    /// 1–100 scalars.
    pub description: String,
    /// Localized descriptions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_localizations: BTreeMap<String, String>,
    /// Required options come before optional ones; never on subcommands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// ≤ 25 fixed choices (string, integer and number options).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    /// Subcommand and group children.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<CommandOption>,
    /// Channel options: the kinds offered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_types: Vec<ChannelKind>,
    /// Integer and number bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_value: Option<f64>,
    /// Integer and number bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_value: Option<f64>,
    /// String length bounds, 0–6 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    /// String length bounds, 1–6 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// The bot suggests values as the invoker types (not with `choices`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autocomplete: bool,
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
