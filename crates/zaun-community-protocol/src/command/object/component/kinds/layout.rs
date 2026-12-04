//! Components V2 layout kinds and the modal-only kinds (§8.14).

use serde::{Deserialize, Serialize};

use super::SelectOption;
use crate::command::object::Component;
use crate::ids::AttachmentId;

/// Type 9.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–3 text displays.
    pub components: Vec<Component>,
    /// A button or a thumbnail.
    pub accessory: Box<Component>,
}

/// Type 10.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextDisplay {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// Markdown, 1–4 000 scalars (all text displays together ≤ 4 000).
    pub content: String,
}

/// Type 11.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// An image attachment of the same message.
    pub media: AttachmentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Alt text, ≤ 1 024 scalars.
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Blurred until clicked.
    pub spoiler: bool,
}

/// One picture of a media gallery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    /// An image attachment of the same message.
    pub media: AttachmentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Alt text, ≤ 1 024 scalars.
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Blurred until clicked.
    pub spoiler: bool,
}

/// Type 12.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaGallery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// 1–10 pictures.
    pub items: Vec<MediaItem>,
}

/// Type 13.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileComponent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// An attachment of the same message.
    pub file: AttachmentId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Hidden until clicked.
    pub spoiler: bool,
}

/// Type 14.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Separator {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Draws a line; default true.
    pub divider: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 1 small, 2 large.
    pub spacing: Option<u8>,
}

/// Type 17.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the message.
    pub id: Option<u32>,
    /// Types 1, 9, 10, 12, 13, 14.
    pub components: Vec<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// `0x000000`–`0xFFFFFF`.
    pub accent_color: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Blurred until clicked.
    pub spoiler: bool,
}

/// Type 18.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–45 scalars.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 100 scalars.
    pub description: Option<String>,
    /// One input: 3, 4, 5–8, 19, 21, 22 or 23.
    pub component: Box<Component>,
}

/// Type 19.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileUpload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// 0–10, default 1.
    pub min_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// ≤ 10, default 1.
    pub max_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default true.
    pub required: Option<bool>,
}

/// Type 21.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioGroup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    /// 2–10.
    pub options: Vec<SelectOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default true.
    pub required: Option<bool>,
}

/// Type 22.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckboxGroup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    /// 1–10.
    pub options: Vec<SelectOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default 0.
    pub min_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default the number of options.
    pub max_values: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Default true.
    pub required: Option<bool>,
}

/// Type 23. Never required; use a one-option checkbox group for that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkbox {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unique in the modal.
    pub id: Option<u32>,
    /// 1–100 bytes.
    pub custom_id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Checked initially.
    pub default: bool,
}
