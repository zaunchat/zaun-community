//! `bot.install` (§8.13).

use crate::prelude::*;

use super::source::InstallSource;
use crate::command::object::{Capabilities, Grants};
use crate::ids::AttachmentId;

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
    /// The signed registry catalog the package was chosen from, for the bot card's badge.
    /// Absent: the source is `direct`. Hosts that predate it ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<InstallSource>,
}

impl Validate for Install {
    fn validate(&self) -> Result<(), BodyError> {
        self.grants.as_ref().map_or(Ok(()), Validate::validate)?;
        self.source
            .as_ref()
            .map_or(Ok(()), |s| s.check(self.package))
    }
}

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
