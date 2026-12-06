//! [`Interaction`] as delivered to bots, and its metadata (§8.14).

use serde::{Deserialize, Serialize};

use super::data::InteractionData;
use super::kind::InteractionType;
use crate::bits::Permissions;
use crate::command::object::{Member, Message};
use crate::ids::{BotId, ChannelId, InteractionId, MemberId};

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
}
