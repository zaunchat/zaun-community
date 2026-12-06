//! `bot.configure` (§8.13).

use crate::prelude::*;

use std::collections::BTreeMap;

use crate::command::object::config_key_ok;
use crate::limits::{BOT_CONFIG_KEYS, BOT_CONFIG_VALUE_MAX};

/// `bot.configure`: the owner sets or clears values of the settings the bot's manifest
/// declares. With neither, it only reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configure {
    /// The bot.
    pub bot_id: BotId,
    /// Values to set, by key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, String>,
    /// Keys to clear (back to their default).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<String>,
}

/// `bot.configure` response: the values the owner set, secrets shown as `"••••"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configured {
    /// Key to value.
    pub values: BTreeMap<String, String>,
}

/// How a secret value is shown.
pub const MASKED: &str = "••••";

impl Validate for Configure {
    fn validate(&self) -> Result<(), BodyError> {
        check::count("set", self.set.len(), BOT_CONFIG_KEYS)?;
        check::count("unset", self.unset.len(), BOT_CONFIG_KEYS)?;
        for (key, value) in &self.set {
            if !config_key_ok(key) {
                return Err(BodyError::bad(&format!("config.{key}"), "is not a key"));
            }
            if value.len() > BOT_CONFIG_VALUE_MAX {
                return Err(BodyError::bad(&format!("config.{key}"), "is over 4 KiB"));
            }
        }
        if let Some(key) = self.unset.iter().find(|k| !config_key_ok(k)) {
            return Err(BodyError::bad(&format!("config.{key}"), "is not a key"));
        }
        Ok(())
    }
}
