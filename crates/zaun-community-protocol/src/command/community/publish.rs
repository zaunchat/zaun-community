//! `community.descriptor.publish` (§8.1).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::json::SignedJson;
use crate::limits::ICON_MAX;

/// `community.descriptor.publish` (§8.1). Owner only; larger envelope limit (§12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescriptorPublish {
    /// The new signed descriptor (revision > current).
    pub descriptor: SignedJson,
    /// The new signed delegation; omitted (or `null`) when unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// The icon bytes, when the descriptor's icon hash changed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "check::opt_bytes"
    )]
    pub icon: Option<Vec<u8>>,
}

/// `community.descriptor.publish` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The accepted revision.
    pub revision: u64,
}

impl Validate for DescriptorPublish {
    fn validate(&self) -> Result<(), BodyError> {
        let len = self.icon.as_ref().map_or(0, Vec::len);
        check::count("icon", len, ICON_MAX)
    }
}
