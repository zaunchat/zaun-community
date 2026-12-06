//! `interaction.followup` (§8.14).

use serde::{Deserialize, Serialize};

use crate::command::object::MessageBody;
use crate::command::{BodyError, Validate};
use crate::ids::InteractionId;

/// `interaction.followup` and `interaction.original.edit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Followup {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// The message.
    #[serde(flatten)]
    pub body: MessageBody,
}

impl Validate for Followup {
    fn validate(&self) -> Result<(), BodyError> {
        self.body.check(true)
    }
}
