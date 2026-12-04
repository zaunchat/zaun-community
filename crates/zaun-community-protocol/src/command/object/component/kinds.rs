//! The fields of each component kind (§8.14). Every kind has an optional `id`, unique in its
//! message, which the host assigns when absent.

use serde::{Deserialize, Serialize};

use super::Component;
use crate::model::ChannelKind;

/// Type 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–5 buttons, or one select.
    pub components: Vec<Component>,
}

/// Button `style`: 1 primary, 2 secondary, 3 success, 4 danger, 5 link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum ButtonStyle {
    /// 1.
    Primary,
    /// 2.
    Secondary,
    /// 3.
    Success,
    /// 4.
    Danger,
    /// 5: opens `url` after the reader confirms; sends no interaction.
    Link,
}

impl TryFrom<u8> for ButtonStyle {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        Ok(match v {
            1 => Self::Primary,
            2 => Self::Secondary,
            3 => Self::Success,
            4 => Self::Danger,
            5 => Self::Link,
            _ => return Err(format!("unsupported button style {v}")),
        })
    }
}

impl From<ButtonStyle> for u8 {
    fn from(s: ButtonStyle) -> Self {
        s as Self + 1
    }
}

/// Type 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// The look, and whether it is a link.
    pub style: ButtonStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 80 scalars.
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// A Unicode emoji.
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Styles 1–4.
    pub custom_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Style 5: an `https://` link.
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Shown but not clickable.
    pub disabled: bool,
}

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

/// Text input `style`: 1 short, 2 paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum TextInputStyle {
    /// 1: one line.
    Short,
    /// 2: several lines.
    Paragraph,
}

impl TryFrom<u8> for TextInputStyle {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, String> {
        match v {
            1 => Ok(Self::Short),
            2 => Ok(Self::Paragraph),
            _ => Err(format!("unsupported text input style {v}")),
        }
    }
}

impl From<TextInputStyle> for u8 {
    fn from(s: TextInputStyle) -> Self {
        s as Self + 1
    }
}

/// Type 4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    /// Short or paragraph.
    pub style: TextInputStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 0–4 000.
    pub min_length: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 1–4 000.
    pub max_length: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default true.
    pub required: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Prefilled text, ≤ 4 000 scalars.
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 100 scalars.
    pub placeholder: Option<String>,
}

mod layout;

pub use layout::{
    Checkbox, CheckboxGroup, Container, FileComponent, FileUpload, Label, MediaGallery, MediaItem,
    RadioGroup, Section, Separator, TextDisplay, Thumbnail,
};
