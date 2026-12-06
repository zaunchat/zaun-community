//! [`TextInput`] and its styles (§8.14).

use serde::{Deserialize, Serialize};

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
