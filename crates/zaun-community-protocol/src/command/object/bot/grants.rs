//! What the owner granted a bot (§8.13).

use serde::{Deserialize, Serialize};

use super::capabilities::Capabilities;
use crate::bits::Permissions;

/// A bot's grants: permission bits (its managed role) and capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Grants {
    /// The managed role's bits.
    pub permissions: Permissions,
    /// Capabilities.
    pub capabilities: Capabilities,
}

impl Grants {
    /// Whether `self` asks for nothing beyond `other`.
    #[must_use]
    pub fn within(&self, other: &Self) -> bool {
        other.permissions.contains(self.permissions)
            && self.capabilities.within(&other.capabilities)
    }

    /// What both allow.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            permissions: self.permissions & other.permissions,
            capabilities: self.capabilities.intersect(&other.capabilities),
        }
    }
}
