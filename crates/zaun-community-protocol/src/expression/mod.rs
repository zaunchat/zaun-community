//! Custom emoji and stickers (specification §8.16): limits, names, the `<:name:id>` text
//! form, the image header checks and the catalogue revision. The command bodies are in
//! [`crate::command::expression`], the object in [`crate::command::object::Expression`].

mod image;
mod limits;
mod markup;
mod name;
mod rev;
#[cfg(test)]
mod tests;

pub use image::{EXPRESSION_FORMATS, Format, ImageError, ImageInfo, inspect, inspect_as, strip};
pub use limits::*;
pub use markup::{EmojiRef, Segment, find, segments, with_fallbacks};
pub use name::{emoji_name_from, emoji_name_ok, sticker_name_ok};
pub use rev::rev;

/// The caption of the SimpleX file that carries image `sha3` (§8.16).
#[must_use]
pub fn image_caption(sha3: &[u8; 32]) -> String {
    format!("{IMAGE_CAPTION_PREFIX}{}", crate::b64::encode(sha3))
}

/// The image a caption names, when it is an expression image caption.
#[must_use]
pub fn parse_image_caption(text: &str) -> Option<[u8; 32]> {
    crate::b64::decode_array(text.strip_prefix(IMAGE_CAPTION_PREFIX)?).ok()
}

use crate::command::object::ExpressionKind;

/// The largest image and side `kind` may have: `(bytes, pixels)`.
#[must_use]
pub const fn caps(kind: ExpressionKind) -> (u64, u32) {
    match kind {
        ExpressionKind::Emoji => (EMOJI_BYTES_MAX, EMOJI_SIDE_MAX),
        ExpressionKind::Sticker => (STICKER_BYTES_MAX, STICKER_SIDE_MAX),
    }
}

/// Why an image cannot be an expression of some kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The header or container is refused.
    #[error(transparent)]
    Image(#[from] ImageError),
    /// More bytes than the kind takes.
    #[error("larger than {0} bytes")]
    TooLarge(u64),
    /// Wider or taller than the kind takes.
    #[error("wider or taller than {0} pixels")]
    TooWide(u32),
}

/// Checks `bytes`, declared as `mime`, as an image for `kind`: the format and its header,
/// no metadata, and the kind's byte and pixel caps. Returns what the header says.
///
/// # Errors
/// [`Refusal`].
pub fn check_image(kind: ExpressionKind, bytes: &[u8], mime: &str) -> Result<ImageInfo, Refusal> {
    let (max_bytes, max_side) = caps(kind);
    if bytes.len() as u64 > max_bytes {
        return Err(Refusal::TooLarge(max_bytes));
    }
    let info = inspect(bytes, mime)?;
    if info.width > max_side || info.height > max_side {
        return Err(Refusal::TooWide(max_side));
    }
    Ok(info)
}
