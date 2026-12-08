//! `expression.create` (§8.16): makes a custom emoji or sticker from an image the member
//! uploaded (or one this community already has under the same hash).

use crate::prelude::*;

use crate::command::object::ExpressionKind;
use crate::expression::{EXPRESSION_FORMATS, Format, emoji_name_ok, sticker_name_ok};

/// `expression.create`. The response is the new expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// Emoji or sticker.
    pub kind: ExpressionKind,
    /// An emoji: `[a-z0-9_]`, 2–32. A sticker: 2–32 scalars.
    pub name: String,
    /// SHA3-256 of the uploaded image, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// `image/png` (APNG included), `image/gif` or `image/webp`; the bytes must be that.
    pub mime: String,
    /// Stickers only: 1–100 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Stickers only, optional: a related Unicode emoji (one emoji when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        super::hash("sha3_256", &self.sha3_256)?;
        if !Format::from_mime(&self.mime).is_some_and(|f| EXPRESSION_FORMATS.contains(&f)) {
            return Err(BodyError::bad(
                "mime",
                "not image/png, image/gif or image/webp",
            ));
        }
        match self.kind {
            ExpressionKind::Emoji => {
                if !emoji_name_ok(&self.name) {
                    return Err(BodyError::bad("name", "2-32 of a-z, 0-9 and _"));
                }
                if self.description.is_some() || self.tag.is_some() {
                    return Err(BodyError::bad("tag", "only stickers have a tag"));
                }
                Ok(())
            }
            ExpressionKind::Sticker => {
                if !sticker_name_ok(&self.name) {
                    return Err(BodyError::bad("name", "2-32 characters"));
                }
                super::description(self.description.as_ref())?;
                match self.tag.as_deref() {
                    Some(tag) => check::emoji("tag", tag),
                    None => Ok(()),
                }
            }
        }
    }
}
