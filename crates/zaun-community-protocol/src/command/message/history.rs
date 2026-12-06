//! `message.history` (§8.5).

use serde::{Deserialize, Serialize};

use crate::command::object::Message;
use crate::command::{BodyError, Validate, check};
use crate::limits::PAGE_SMALL;

/// `message.history` (§8.5).
///
/// SPEC: the spec does not say how `before` and `after` combine; when both are given this
/// crate requires `after < before`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Only messages with a lower `channel_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Only messages with a higher `channel_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// 1–100.
    pub limit: u32,
}

/// `message.history` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    /// Visible, undeleted messages.
    pub messages: Vec<Message>,
    /// More exist in the requested direction.
    pub has_more: bool,
    /// The member's floor in this channel (§10.6).
    pub floor: u64,
}

impl Validate for History {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)?;
        if let Some(before) = self.before {
            check::json_safe("before", before)?;
        }
        if let Some(after) = self.after {
            check::json_safe("after", after)?;
        }
        match (self.after, self.before) {
            (Some(after), Some(before)) if after >= before => {
                Err(BodyError::bad("after", "must be below before"))
            }
            _ => Ok(()),
        }
    }
}
