//! Bot and interaction event bodies (§9.2, §8.13, §8.14).

use serde::{Deserialize, Serialize};

use crate::command::object::{ApplicationCommand, Choice, Component, Message};
use crate::ids::{BotId, InteractionId, MemberId};

/// `bot.removed`: `{bot_id, member_id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotRemoved {
    /// The bot.
    pub bot_id: BotId,
    /// Its member.
    pub member_id: MemberId,
}

/// `command.updated`: one bot's whole command list (`[]` while disabled or removed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandsUpdated {
    /// The bot.
    pub bot_id: BotId,
    /// Its commands.
    pub commands: Vec<ApplicationCommand>,
}

/// `op` of `interaction.message`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EphemeralOp {
    /// A new ephemeral message.
    Created,
    /// It changed.
    Updated,
    /// It is gone.
    Deleted,
}

/// `interaction.message`: an ephemeral message, to the invoker only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionMessage {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// What happened.
    pub op: EphemeralOp,
    /// The message (absent for `deleted`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Box<Message>>,
}

/// `interaction.modal`: open a modal, to the invoker only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionModal {
    /// The interaction that opened it; submit with it as `modal_id`.
    pub interaction_id: InteractionId,
    /// The modal's `custom_id`.
    pub custom_id: String,
    /// 1–45 scalars.
    pub title: String,
    /// 1–5 labels or text displays.
    pub components: Vec<Component>,
}

/// `interaction.autocomplete`: suggestions, to the invoker only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractionAutocomplete {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// ≤ 25.
    pub choices: Vec<Choice>,
}

/// Why an interaction failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailReason {
    /// No answer within 3 s.
    Timeout,
    /// The bot trapped or answered with an error.
    BotError,
    /// The bot is disabled, crashed or not connected.
    BotUnavailable,
}

/// `interaction.failed`, to the invoker only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionFailed {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// Why.
    pub reason: FailReason,
}

/// `dm.closed`: to the closer's own stream (§8.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmClosed {
    /// The DM.
    pub channel_id: crate::ids::ChannelId,
}
