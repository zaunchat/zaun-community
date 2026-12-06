//! [`ActionRow`]: a row of interactive components (§8.14).

use serde::{Deserialize, Serialize};

use crate::command::object::component::Component;

/// Type 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–5 buttons, or one select.
    pub components: Vec<Component>,
}
