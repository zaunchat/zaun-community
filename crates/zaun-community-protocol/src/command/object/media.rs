//! Media hints on an attachment (specification §8.5): size, length and a ThumbHash preview.

use crate::prelude::*;

use crate::limits::{MEDIA_DIMENSION_MAX, MEDIA_PREVIEW_MAX};

/// Media hints the uploader sets on an attachment (§8.5): its picture or video's size, its
/// length, and a blurred preview (a ThumbHash). The host checks only their bounds; it cannot
/// check them against the bytes (a relay-only file never reaches it), so readers use them only
/// to lay out a placeholder and always use the decoded file's own size once it loads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaHints {
    /// Width in pixels, 1–16 384; with `height`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels, 1–16 384; with `width`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// A video's or a sound's length, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// A ThumbHash of a picture or a video's poster, 1–64 bytes, base64url.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::command::check::opt_bytes"
    )]
    pub preview: Option<Vec<u8>>,
}

impl MediaHints {
    /// Bounds only: dimensions 1–16 384 and given together, a preview of 1–64 bytes.
    ///
    /// # Errors
    /// `BAD_REQUEST` naming the field.
    pub fn check(&self) -> Result<(), BodyError> {
        let dim = |field: &str, v: Option<u32>| match v {
            Some(n) if !(1..=MEDIA_DIMENSION_MAX).contains(&n) => {
                Err(BodyError::bad(field, "1 to 16384 pixels"))
            }
            _ => Ok(()),
        };
        dim("width", self.width)?;
        dim("height", self.height)?;
        if self.width.is_some() != self.height.is_some() {
            return Err(BodyError::bad("height", "width and height come together"));
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.is_empty() || p.len() > MEDIA_PREVIEW_MAX)
        {
            return Err(BodyError::bad("preview", "1 to 64 bytes"));
        }
        Ok(())
    }
}
