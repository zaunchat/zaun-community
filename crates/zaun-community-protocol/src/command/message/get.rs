//! `message.get` (§8.5).

use crate::prelude::*;

/// `message.get` (§8.5): one message of the envelope's channel, as `message.history` would
/// show it to the member. The response is the [`Message`](crate::command::object::Message).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Get {
    /// The message.
    pub message_id: MessageId,
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
