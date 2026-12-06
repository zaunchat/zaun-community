//! `bot.grant` (§8.13).

use crate::prelude::*;

use super::install::GrantChoice;
use crate::command::object::Capabilities;

/// `bot.grant`: the new effective grants, replacing the old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The bot.
    pub bot_id: BotId,
    /// Bits of the managed role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    /// Capabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
}

impl Validate for Grant {
    fn validate(&self) -> Result<(), BodyError> {
        if self.permissions.is_none() && self.capabilities.is_none() {
            return Err(BodyError::bad(
                "permissions",
                "give permissions or capabilities",
            ));
        }
        GrantChoice {
            permissions: self.permissions,
            capabilities: self.capabilities.clone(),
        }
        .validate()
    }
}
