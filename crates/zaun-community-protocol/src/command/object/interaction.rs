//! Interactions as delivered to bots, and their parts (specification §8.14).

mod body;

pub use body::{MessageBody, flags};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Attachment, Channel, CommandType, Member, Message, OptionType, Role};
use crate::bits::Permissions;
use crate::ids::{
    AttachmentId, BotId, ChannelId, CommandId, InteractionId, MemberId, MessageId, RoleId,
};

/// `type` of an interaction (Discord's numbers; `PING` is not used).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum InteractionType {
    /// 2: a slash, user or message command.
    ApplicationCommand,
    /// 3: a button or select.
    MessageComponent,
    /// 4: partial input of an autocomplete option.
    Autocomplete,
    /// 5: a submitted modal.
    ModalSubmit,
}

impl TryFrom<u8> for InteractionType {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        match v {
            2 => Ok(Self::ApplicationCommand),
            3 => Ok(Self::MessageComponent),
            4 => Ok(Self::Autocomplete),
            5 => Ok(Self::ModalSubmit),
            _ => Err(format!("unsupported interaction type {v}")),
        }
    }
}

impl From<InteractionType> for u8 {
    fn from(t: InteractionType) -> Self {
        t as Self + 2
    }
}

/// An option value as the invoker gave it: a string, number, boolean or id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValueKind {
    /// Booleans.
    Bool(bool),
    /// Integers and numbers.
    Number(f64),
    /// Strings and ids (base64url).
    String(String),
}

/// One option of an invoked command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionValue {
    /// The option's name.
    pub name: String,
    /// The option's type.
    #[serde(rename = "type")]
    pub kind: OptionType,
    /// Absent for subcommands and groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<OptionValueKind>,
    /// A subcommand's options.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionValue>,
    /// The option being typed (autocomplete only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
}

/// One submitted modal input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmittedInput {
    /// The component's `type`: set by the host on what the bot receives (from the modal it
    /// opened), ignored from the invoker.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<u8>,
    /// The component's `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// The component's `custom_id`.
    pub custom_id: String,
    /// Text inputs and checkboxes (`"true"`/`"false"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Selects, radio and checkbox groups, file uploads (attachment ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// Objects an interaction refers to, resolved by the host.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Resolved {
    /// Members.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<MemberId, Member>,
    /// Roles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<RoleId, Role>,
    /// Channels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<ChannelId, Channel>,
    /// Messages.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub messages: BTreeMap<MessageId, Message>,
    /// Attachments.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attachments: BTreeMap<AttachmentId, Attachment>,
}

impl Resolved {
    /// Nothing resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `data` of an interaction, by type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum InteractionData {
    /// Types 2 and 4.
    Command {
        /// The command.
        command_id: CommandId,
        /// Its name.
        name: String,
        /// Slash, user or message.
        #[serde(rename = "type")]
        kind: CommandType,
        /// The values given.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<OptionValue>,
        /// Referenced objects.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
        /// The member (`USER`) or message (`MESSAGE`) acted on, base64url.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_id: Option<String>,
    },
    /// Type 3.
    Component {
        /// The component's `custom_id`.
        custom_id: String,
        /// Its type number.
        component_type: u8,
        /// Chosen values of a select.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<String>,
        /// Entities chosen in an entity select.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
    },
    /// Type 5.
    Modal {
        /// The modal's `custom_id`.
        custom_id: String,
        /// The inputs.
        components: Vec<SubmittedInput>,
        /// Uploaded files and chosen entities.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
    },
}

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
