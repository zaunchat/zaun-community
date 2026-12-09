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
    /// The `zaun:bot` worlds this host installs and runs (`SUPPORTED_WORLDS`), so a client
    /// can pick a registry release the host runs before downloading it. Empty when the host
    /// runs no bots; absent from hosts before zaun-host 0.8.2.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worlds: Vec<String>,
}
