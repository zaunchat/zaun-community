//! Option values a member submitted (§8.14).

use serde::{Deserialize, Serialize};

use crate::command::object::OptionType;

/// An option value as the invoker gave it: a string, number, boolean or id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValueKind {
    /// Booleans.
    Bool(bool),
    /// Integers and numbers.
    Number(f64),
    /// Strings and ids (base64url).
    String(String),
}

// Option values come from JSON, which has no NaN: equality is total.
impl Eq for OptionValueKind {}

/// One option of an invoked command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionValue {
    /// The option's name.
    pub name: String,
    /// The option's type.
    #[serde(rename = "type")]
    pub kind: OptionType,
    /// Absent for subcommands and groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<OptionValueKind>,
    /// A subcommand's options.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionValue>,
    /// The option being typed (autocomplete only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
}

impl Eq for OptionValue {}

impl OptionValue {
    /// The options as `interaction_metadata.options` shows them to every reader: attachment
    /// options left out (subcommands keep theirs), and `focused` cleared.
    #[must_use]
    pub fn shareable(options: &[Self]) -> Vec<Self> {
        options
            .iter()
            .filter(|o| o.kind != OptionType::Attachment)
            .map(|o| Self {
                name: o.name.clone(),
                kind: o.kind,
                value: o.value.clone(),
                options: Self::shareable(&o.options),
                focused: false,
            })
            .collect()
    }
}

/// One submitted modal input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmittedInput {
    /// The component's `type`: set by the host on what the bot receives (from the modal it
    /// opened), ignored from the invoker.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<u8>,
    /// The component's `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// The component's `custom_id`.
    pub custom_id: String,
    /// Text inputs and checkboxes (`"true"`/`"false"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Selects, radio and checkbox groups, file uploads (attachment ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}
