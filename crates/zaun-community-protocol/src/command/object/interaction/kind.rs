//! [`InteractionType`]: what started an interaction (§8.14).

use serde::{Deserialize, Serialize};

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
