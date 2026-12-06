//! `interaction.original.edit` (§8.14).

use crate::prelude::*;

use crate::command::object::MessageBody;
use crate::ids::InteractionId;

/// `interaction.original.edit`: absent fields stay unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalEdit {
    /// The interaction.
    pub interaction_id: InteractionId,
    /// The changes.
    #[serde(flatten)]
    pub body: MessageBody,
}

impl Validate for OriginalEdit {
    fn validate(&self) -> Result<(), BodyError> {
        self.body.check(false)
    }
}
