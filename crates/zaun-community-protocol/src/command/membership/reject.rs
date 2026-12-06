//! `membership.reject` (§8.9).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::REASON_MAX;

/// `membership.reject` (§8.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reject {
    /// A `pending` member.
    pub member_id: MemberId,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// 0–2 592 000 (30 days): for this long the rejected member key can neither request
    /// membership nor redeem an invitation here (`ADMISSION_CLOSED`). Default
    /// [`REJECT_COOLDOWN_DEFAULT_S`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_s: Option<u64>,
}

/// `membership.reject`'s `cooldown_s` when absent: one day.
pub const REJECT_COOLDOWN_DEFAULT_S: u64 = 86_400;

/// The longest `membership.reject` `cooldown_s`: 30 days.
pub const REJECT_COOLDOWN_MAX_S: u64 = 2_592_000;

impl Reject {
    /// The cooldown in ms: `cooldown_s`, or the default.
    #[must_use]
    pub fn cooldown_ms(&self) -> u64 {
        self.cooldown_s
            .unwrap_or(REJECT_COOLDOWN_DEFAULT_S)
            .saturating_mul(1000)
    }
}

impl Validate for Reject {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))?;
        self.cooldown_s.map_or(Ok(()), |s| {
            check::range("cooldown_s", s, 0, REJECT_COOLDOWN_MAX_S)
        })
    }
}
