//! `bot.enable`, `bot.disable`, `bot.get` and `bot.remove` (§8.13): the bodies that only
//! name a bot.

use crate::prelude::*;

/// `bot.enable`, `bot.disable`, `bot.get`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// The bot.
    pub bot_id: BotId,
}

/// `bot.remove`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remove {
    /// The bot.
    pub bot_id: BotId,
    /// Delete its storage and package too (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_data: Option<bool>,
}

/// `bot.enable` (distinct type so the command table can name it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enable {
    /// The bot.
    pub bot_id: BotId,
}

/// `bot.disable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disable {
    /// The bot.
    pub bot_id: BotId,
}

macro_rules! no_checks {
    ($($t:ty),*) => { $(impl Validate for $t { fn validate(&self) -> Result<(), BodyError> { Ok(()) } })* };
}
no_checks!(Target, Remove, Enable, Disable);
