//! `message.delete` (§8.5).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::MessageId;
use crate::limits::REASON_MAX;

/// `message.delete` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delete {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 512 scalars (audited when a moderator deletes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}
