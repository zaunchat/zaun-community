//! Interaction commands (specification §8.14): `interaction.create` from members, and the
//! bot's `interaction.respond`, follow-ups and original edits.

mod raw;
mod validate;

use serde::{Deserialize, Serialize};

use super::object::{Choice, Component, InteractionType, MessageBody, OptionValue, SubmittedInput};
use crate::ids::{InteractionId, MessageId};

/// `interaction.create` data, by type.
#[derive(Debug, Clone, PartialEq)]
pub enum CreateData {
    /// Types 2 and 4.
    Command {
        /// The command.
        command_id: crate::ids::CommandId,
        /// Values given (one `focused` for type 4).
        options: Vec<OptionValue>,
        /// `USER` / `MESSAGE` target, base64url.
        target_id: Option<String>,
    },
    /// Type 3.
    Component {
        /// The message holding the component.
        message_id: MessageId,
        /// The component.
        custom_id: String,
        /// Chosen values of a select.
        values: Vec<String>,
    },
    /// Type 5.
    Modal {
        /// The interaction that opened the modal.
        modal_id: InteractionId,
        /// The modal's `custom_id`.
        custom_id: String,
        /// The inputs.
        components: Vec<SubmittedInput>,
    },
}

/// `interaction.create`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "raw::RawCreate", into = "raw::RawCreate")]
pub struct Create {
    /// 2–5.
    pub kind: InteractionType,
    /// By type.
    pub data: CreateData,
}

/// `interaction.create` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The new interaction.
    pub interaction_id: InteractionId,
}

/// Interaction response types (Discord's callback numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum ResponseType {
    /// 4: a message.
    ChannelMessage,
    /// 5: a loading message, edited later.
    DeferredChannelMessage,
    /// 6: acknowledge a component without a visible change yet.
    DeferredUpdateMessage,
    /// 7: edit the component's message.
    UpdateMessage,
    /// 8: autocomplete choices.
    AutocompleteResult,
    /// 9: open a modal.
    Modal,
}

impl TryFrom<u8> for ResponseType {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        Ok(match v {
            4 => Self::ChannelMessage,
            5 => Self::DeferredChannelMessage,
            6 => Self::DeferredUpdateMessage,
            7 => Self::UpdateMessage,
            8 => Self::AutocompleteResult,
            9 => Self::Modal,
            _ => return Err(format!("unsupported response type {v}")),
        })
    }
}

impl From<ResponseType> for u8 {
    fn from(t: ResponseType) -> Self {
        t as Self + 4
    }
}

/// Response data, by type.
#[derive(Debug, Clone, PartialEq)]
pub enum ResponseData {
    /// Types 4 and 7.
    Message(Box<MessageBody>),
    /// Type 5: only `EPHEMERAL` may be set.
    Deferred {
        /// Flags.
        flags: Option<u32>,
    },
    /// Type 6.
    None,
    /// Type 8.
    Autocomplete {
        /// ≤ 25.
        choices: Vec<Choice>,
    },
    /// Type 9.
    Modal {
        /// 1–100 bytes.
        custom_id: String,
        /// 1–45 scalars.
        title: String,
        /// 1–5 labels or text displays.
        components: Vec<Component>,
    },
}

/// `interaction.respond`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "raw::RawRespond", into = "raw::RawRespond")]
pub struct Respond {
    /// The bot's own interaction.
    pub interaction_id: InteractionId,
    /// What to do.
    pub kind: ResponseType,
    /// By type.
    pub data: ResponseData,
}

/// `interaction.respond` and `interaction.followup` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Replied {
    /// The channel message created or edited; absent for ephemeral and invisible responses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
}

/// `interaction.followup` and `interaction.original.edit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Followup {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// The message.
    #[serde(flatten)]
    pub body: MessageBody,
}

/// `interaction.original.edit`: absent fields stay unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalEdit {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// The changes.
    #[serde(flatten)]
    pub body: MessageBody,
}

/// `interaction.original.delete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalDelete {
    /// The interaction.
    pub interaction_id: InteractionId,
}
