//! `interaction.original.delete` (§8.14).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::InteractionId;

/// `interaction.original.delete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalDelete {
    /// The interaction.
    pub interaction_id: InteractionId,
}

impl Validate for OriginalDelete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
