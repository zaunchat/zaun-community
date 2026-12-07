//! `expression.update` (§8.16): renames an expression, or changes a sticker's description or
//! tag. The image never changes: a new image is a new expression.

use crate::prelude::*;

use crate::expression::sticker_name_ok;
use crate::ids::ExpressionId;

/// `expression.update`: any of `name`, `description` (`null` clears), `tag`. The response
/// is the expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The expression.
    pub expression_id: ExpressionId,
    /// New name (an emoji's must be `[a-z0-9_]`, which the host checks by kind).
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub name: Patch<String>,
    /// A sticker's new description; `null` removes it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub description: Patch<String>,
    /// A sticker's new tag.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub tag: Patch<String>,
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        if self.name.is_keep() && self.description.is_keep() && self.tag.is_keep() {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("name", &self.name)?;
        check::not_null("tag", &self.tag)?;
        if let Some(name) = check::set(&self.name)
            && !sticker_name_ok(name)
        {
            return Err(BodyError::bad("name", "2-32 characters"));
        }
        super::description(check::set(&self.description))?;
        if let Some(tag) = check::set(&self.tag) {
            check::emoji("tag", tag)?;
        }
        Ok(())
    }
}
