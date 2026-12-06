//! `member.timeout` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::REASON_MAX;

/// `member.timeout` (§8.3). `until` is absolute; the 28-day bound needs the host clock, so
/// it is checked by [`Command::validate_at`](crate::command::Command::validate_at).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeout {
    /// The member.
    pub member_id: MemberId,
    /// End of the timeout, ms; `null` clears. Required.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub until: Option<u64>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for Timeout {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.until.map_or(Ok(()), |u| check::json_safe("until", u))
    }
}
