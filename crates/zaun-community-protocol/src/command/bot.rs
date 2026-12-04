//! Bot management commands (specification §8.13). Install, update, grant, enable, disable,
//! remove and register are the owner's alone; list and get are open to every member.

use serde::{Deserialize, Serialize};

use super::object::{BotCard, Capabilities, Grants};
use super::{BodyError, Validate, check};
use crate::bits::Permissions;
use crate::ids::{AttachmentId, BotId, MemberId};
use crate::limits::DISPLAY_NAME;

/// Optional grant choices of `bot.install`: absent means everything the manifest asks for,
/// within the operator's ceiling.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GrantChoice {
    /// Permission bits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    /// Capabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
}

impl Validate for GrantChoice {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(bits) = self.permissions {
            check::known_bits("grants.permissions", bits)?;
        }
        self.capabilities
            .as_ref()
            .map_or(Ok(()), |c| c.check("grants.capabilities"))
    }
}

/// `bot.install`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    /// A stored attachment the owner uploaded, holding the `.zbot` package.
    pub package: AttachmentId,
    /// What to grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<GrantChoice>,
    /// Where the managed role goes (default: directly above `@everyone`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_position: Option<u32>,
}

/// `bot.update`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The bot.
    pub bot_id: BotId,
    /// The new package.
    pub package: AttachmentId,
}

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

/// `bot.register`: mark an existing member as an external bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Register {
    /// The member.
    pub member_id: MemberId,
    /// The card's name (default: the member's display name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `bot.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

/// `bot.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bots {
    /// Every installed bot.
    pub bots: Vec<BotCard>,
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

impl Validate for Install {
    fn validate(&self) -> Result<(), BodyError> {
        self.grants.as_ref().map_or(Ok(()), Validate::validate)
    }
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

impl Validate for Register {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("name", self.name.as_deref(), DISPLAY_NAME)
    }
}

macro_rules! no_checks {
    ($($t:ty),*) => { $(impl Validate for $t { fn validate(&self) -> Result<(), BodyError> { Ok(()) } })* };
}
no_checks!(Update, Target, Remove, List, Enable, Disable);

/// Full grants from a choice and the manifest's request.
#[must_use]
pub fn chosen(choice: Option<&GrantChoice>, request: &Grants) -> Grants {
    Grants {
        permissions: choice
            .and_then(|c| c.permissions)
            .unwrap_or(request.permissions),
        capabilities: choice
            .and_then(|c| c.capabilities.clone())
            .unwrap_or_else(|| request.capabilities.clone()),
    }
}
