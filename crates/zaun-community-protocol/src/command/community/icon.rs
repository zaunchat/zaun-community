//! `community.icon.get` (§8.1).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};

/// `community.icon.get` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IconGet {}

/// `community.icon.get` response; the client checks `SHA3-256(icon)` against the descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon {
    /// PNG or WebP bytes, ≤ 49 152.
    #[serde(with = "crate::b64::bytes")]
    pub icon: Vec<u8>,
}

impl Validate for IconGet {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
