//! A bot's manifest (§8.13).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::capabilities::Capabilities;
use super::grants::Grants;
use crate::bits::Permissions;

/// Resource limits a manifest asks for; the host may lower them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ManifestLimits {
    /// Memory, bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// CPU per call, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<u32>,
}

/// One setting a bot declares in its manifest's `config` table; the owner sets its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigKey {
    /// What it is, shown to the owner (1-200 scalars).
    pub description: String,
    /// Used while the owner has set nothing (≤ 4 KiB); never for a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Masked wherever it is shown, and never logged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

/// The manifest inside a bot package (§8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Lowercase reverse-DNS, equal to the signed header.
    pub app_id: String,
    /// Semantic version, equal to the signed header.
    pub version: String,
    /// The bot member's display name, 1–32 scalars.
    pub name: String,
    /// ≤ 400 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Permission bits it asks for.
    #[serde(default)]
    pub permissions: Permissions,
    /// Capabilities it asks for.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Event types it wants delivered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    /// Requested limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ManifestLimits>,
    /// Where newer packages are published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    /// Settings the owner sets (`bot.configure`): key (`[a-z][a-z0-9_]{0,63}`, ≤ 32) to
    /// description, default and whether it is secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub config: BTreeMap<String, ConfigKey>,
}

impl Manifest {
    /// What the manifest asks for.
    #[must_use]
    pub fn request(&self) -> Grants {
        Grants {
            permissions: self.permissions,
            capabilities: self.capabilities.clone(),
        }
    }
}
