//! `interaction.respond` (§8.14).

use crate::prelude::*;

use crate::command::object::{
    Choice, Component, MessageBody, check_answer_choice, check_modal, flags,
};
use crate::ids::InteractionId;
use crate::limits::AUTOCOMPLETE_CHOICES;

/// Interaction response types (the protocol's callback numbers).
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
#[serde(try_from = "super::raw::RawRespond", into = "super::raw::RawRespond")]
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

impl Validate for Respond {
    fn validate(&self) -> Result<(), BodyError> {
        match &self.data {
            ResponseData::Message(body) => body.check(self.kind == ResponseType::ChannelMessage),
            ResponseData::Deferred { flags: f } => match f.unwrap_or(0) & !flags::EPHEMERAL {
                0 => Ok(()),
                _ => Err(BodyError::bad(
                    "data.flags",
                    "only EPHEMERAL on a deferred response",
                )),
            },
            ResponseData::None => Ok(()),
            ResponseData::Autocomplete { choices } => {
                check::count("data.choices", choices.len(), AUTOCOMPLETE_CHOICES)?;
                choices.iter().try_for_each(check_answer_choice)
            }
            ResponseData::Modal {
                custom_id: id,
                title,
                components,
            } => check_modal(id, title, components),
        }
    }
}
