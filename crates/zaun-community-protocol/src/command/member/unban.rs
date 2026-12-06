//! `member.unban` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::BanId;

/// `member.unban` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unban {
    /// The ban record.
    pub ban_id: BanId,
}

impl Validate for Unban {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
