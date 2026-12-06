//! `community.leave` (§8.1).

use crate::prelude::*;

/// `community.leave` (`{}`). The owner cannot leave (engine: `CONFLICT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Leave {}

impl Validate for Leave {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
