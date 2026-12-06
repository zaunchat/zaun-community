//! String and entity selects (§8.14).

use serde::{Deserialize, Serialize};

use crate::model::ChannelKind;

/// One option of a string select, radio group or checkbox group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    /// ≤ 100 scalars.
    pub label: String,
    /// ≤ 100 scalars; what the bot receives.
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 100 scalars.
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// A Unicode emoji.
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Selected initially.
    pub default: bool,
}

/// Type 3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringSelect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    /// 1–25.
    pub options: Vec<SelectOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 150 scalars.
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 0–25, default 1.
    pub min_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 25, default 1.
    pub max_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Modal only; default true.
    pub required: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Not in a modal.
    pub disabled: bool,
}

/// `default_values` entry kind of an entity select.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultValueKind {
    /// A member id.
    User,
    /// A role id.
    Role,
    /// A channel id.
    Channel,
}

/// A preselected entity of a user, role, mentionable or channel select.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultValue {
    /// The id, base64url.
    pub id: String,
    /// What the id names.
    #[serde(rename = "type")]
    pub kind: DefaultValueKind,
}

/// Types 5–8.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySelect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 150 scalars.
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 0–25, default 1.
    pub min_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 25, default 1.
    pub max_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Preselected entities, ≤ `max_values`.
    pub default_values: Vec<DefaultValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Type 8 only: the channel kinds offered.
    pub channel_types: Vec<ChannelKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Modal only; default true.
    pub required: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Not in a modal.
    pub disabled: bool,
}
