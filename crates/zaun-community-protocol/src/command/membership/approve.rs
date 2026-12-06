//! `membership.approve` (§8.9).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::MemberId;

/// `membership.approve` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approve {
    /// A `pending` or `probation` member.
    pub member_id: MemberId,
    /// From `pending` straight to `active`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_probation: Option<bool>,
}

impl Validate for Approve {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
