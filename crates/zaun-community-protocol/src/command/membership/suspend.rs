//! `membership.suspend` (§8.9).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::REASON_MAX;

/// `membership.suspend` (§8.9). `until` is absolute; the 90-day bound is checked by
/// [`Command::validate_at`](crate::command::Command::validate_at).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suspend {
    /// A `probation` or `active` member.
    pub member_id: MemberId,
    /// End of the suspension, ms; absent or `null` = until restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for Suspend {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.until.map_or(Ok(()), |u| check::json_safe("until", u))
    }
}
