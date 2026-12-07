//! `expression.delete` (§8.16): removes an expression. Messages that showed it keep its id
//! and show a placeholder; the image goes once nothing else in the community uses it.

use crate::prelude::*;

use crate::ids::ExpressionId;

/// `expression.delete`. The response is `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delete {
    /// The expression.
    pub expression_id: ExpressionId,
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
