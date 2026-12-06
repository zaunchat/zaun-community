//! `community.rotations` (§8.1).

use serde::{Deserialize, Serialize};

use super::ROTATIONS_PAGE;
use crate::command::object::SignedRotation;
use crate::command::{BodyError, Validate, check};

/// `community.rotations` (§8.1).
///
/// SPEC: `after` is written `u32` but `rotation_seq` is a `u64` (§4.6); `u64` is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rotations {
    /// Return rotations with `rotation_seq` above this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// 1–4.
    pub limit: u32,
}

/// `community.rotations` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationPage {
    /// Signed rotations in chain order.
    pub rotations: Vec<SignedRotation>,
    /// The `after` for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

impl Validate for Rotations {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, ROTATIONS_PAGE)?;
        self.after.map_or(Ok(()), |a| check::json_safe("after", a))
    }
}
