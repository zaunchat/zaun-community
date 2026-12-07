//! The expression object (specification §8.16): a community's custom emoji or sticker, as
//! the catalogue, the `expression.*` events and the create and update answers carry it.

use crate::prelude::*;

use crate::ids::ExpressionId;

/// What an expression is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ExpressionKind {
    /// A custom emoji: in text as `<:name:id>`, and as a reaction.
    Emoji,
    /// A sticker: sent on a message by id.
    Sticker,
}

/// A custom emoji or sticker. The image is fetched by `sha3_256` (`expression.fetch`) and
/// never changes under that hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expression {
    /// Host-assigned id.
    pub expression_id: ExpressionId,
    /// Emoji or sticker.
    pub kind: ExpressionKind,
    /// An emoji's `[a-z0-9_]` name (unique among the community's emoji), or a sticker's
    /// name (unique among its stickers).
    pub name: String,
    /// More than one frame.
    pub animated: bool,
    /// `image/png`, `image/gif` or `image/webp`, as the bytes are.
    pub mime: String,
    /// SHA3-256 of the image, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// Image size, bytes.
    pub size: u64,
    /// Width in pixels, from the image's header.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// A sticker's description; absent when none, and on emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A sticker's related Unicode emoji (for search and suggestions); absent on emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// When it was created, ms.
    pub created_at: u64,
}

impl Expression {
    /// The `<:name:id>` (or `<a:name:id>`) that shows this emoji in text.
    #[must_use]
    pub fn markup(&self) -> String {
        crate::expression::EmojiRef {
            animated: self.animated,
            name: self.name.clone(),
            id: self.expression_id,
        }
        .markup()
    }
}
