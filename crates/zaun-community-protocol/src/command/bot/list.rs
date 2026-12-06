//! `bot.list` (§8.13).

use crate::prelude::*;

use crate::command::object::BotCard;

/// `bot.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `bot.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bots {
    /// Every installed bot.
    pub bots: Vec<BotCard>,
}
