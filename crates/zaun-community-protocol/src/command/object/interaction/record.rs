//! [`Interaction`] as delivered to bots, and its metadata (§8.14).

use crate::prelude::*;

use super::data::InteractionData;
use super::kind::InteractionType;
use super::option::OptionValue;
use crate::command::object::{Member, Message};
use crate::ids::InteractionId;

/// An interaction as delivered to its bot (`interaction.created`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interaction {
    /// Host-assigned.
    pub interaction_id: InteractionId,
    /// The kind.
    #[serde(rename = "type")]
    pub kind: InteractionType,
    /// The bot it is for.
    pub bot_id: BotId,
    /// Where it happened.
    pub channel_id: ChannelId,
    /// The invoker, as the bot may see it.
    pub member: Member,
    /// The bot's effective permissions in the channel.
    pub app_permissions: Permissions,
    /// The invoker's client locale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    /// Type 3: the message holding the component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Box<Message>>,
    /// By type.
    pub data: InteractionData,
    /// When the host received it, ms.
    pub created_at: u64,
}

/// `interaction_metadata` of a message that answers an interaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionMetadata {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// Its type.
    #[serde(rename = "type")]
    pub kind: InteractionType,
    /// The command's name, for commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The invoker.
    pub member_id: MemberId,
    /// The options the invoker gave a slash command, subcommands nested as in `data.options`,
    /// so a reader can run it again ([`OptionValue::shareable`]): without `focused`, without
    /// attachment options (their ids name the invoker's uploads), and absent when there are
    /// none or they would take more than
    /// [`INTERACTION_OPTIONS_MAX`](crate::limits::INTERACTION_OPTIONS_MAX) bytes of JSON.
    /// Capability `interaction.options`; older hosts never send it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionValue>,
}
