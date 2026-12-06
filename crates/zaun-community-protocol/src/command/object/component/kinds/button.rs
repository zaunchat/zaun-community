//! [`Button`] and its styles (§8.14).

use serde::{Deserialize, Serialize};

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
