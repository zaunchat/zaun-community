//! [`InteractionData`]: an interaction's data, by type (§8.14).

use serde::{Deserialize, Serialize};

use super::option::{OptionValue, SubmittedInput};
use super::resolved::Resolved;
use crate::command::object::CommandType;
use crate::ids::CommandId;

/// `data` of an interaction, by type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum InteractionData {
    /// Types 2 and 4.
    Command {
        /// The command.
        command_id: CommandId,
        /// Its name.
        name: String,
        /// Slash, user or message.
        #[serde(rename = "type")]
        kind: CommandType,
        /// The values given.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<OptionValue>,
        /// Referenced objects.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
        /// The member (`USER`) or message (`MESSAGE`) acted on, base64url.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_id: Option<String>,
    },
    /// Type 3.
    Component {
        /// The component's `custom_id`.
        custom_id: String,
        /// Its type number.
        component_type: u8,
        /// Chosen values of a select.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<String>,
        /// Entities chosen in an entity select.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
    },
    /// Type 5.
    Modal {
        /// The modal's `custom_id`.
        custom_id: String,
        /// The inputs.
        components: Vec<SubmittedInput>,
        /// Uploaded files and chosen entities.
        #[serde(default, skip_serializing_if = "Resolved::is_empty")]
        resolved: Resolved,
    },
}
