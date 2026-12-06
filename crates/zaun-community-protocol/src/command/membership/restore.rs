//! `membership.restore` (§8.9).

use crate::prelude::*;

/// `membership.restore` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    /// A `suspended` member.
    pub member_id: MemberId,
}

impl Validate for Restore {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
