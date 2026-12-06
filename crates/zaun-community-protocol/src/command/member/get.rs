//! `member.get` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::MemberId;

/// `member.get` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Get {
    /// The member.
    pub member_id: MemberId,
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
