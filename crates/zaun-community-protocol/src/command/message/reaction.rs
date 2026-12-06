//! `reaction.add` and `reaction.remove` (§8.5).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::{MemberId, MessageId};

/// `reaction.add` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionAdd {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 64 bytes, a Unicode emoji sequence.
    pub emoji: String,
}

/// `reaction.remove` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionRemove {
    /// The message.
    pub message_id: MessageId,
    /// The emoji.
    pub emoji: String,
    /// Someone else's reaction (needs `MANAGE_MESSAGES`); absent = own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
}

impl Validate for ReactionAdd {
    fn validate(&self) -> Result<(), BodyError> {
        check::emoji("emoji", &self.emoji)
    }
}

impl Validate for ReactionRemove {
    fn validate(&self) -> Result<(), BodyError> {
        check::emoji("emoji", &self.emoji)
    }
}
