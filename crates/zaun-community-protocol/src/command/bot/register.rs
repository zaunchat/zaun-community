//! `bot.register` (§8.13).

use crate::prelude::*;

use crate::limits::DISPLAY_NAME;

/// `bot.register`: mark an existing member as an external bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Register {
    /// The member.
    pub member_id: MemberId,
    /// The card's name (default: the member's display name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Validate for Register {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("name", self.name.as_deref(), DISPLAY_NAME)
    }
}
