//! `member.update` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::DISPLAY_NAME;

/// `member.update` (§8.3): a display-name change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The member (self or another).
    pub member_id: MemberId,
    /// 1–32 scalars.
    pub display_name: String,
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("display_name", &self.display_name, DISPLAY_NAME)
    }
}
