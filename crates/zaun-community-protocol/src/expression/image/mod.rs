//! Image headers for custom emoji, stickers and avatars (specification §8.16, §8.3): the format from its
//! magic bytes, the size from its header, whether it is animated, and whether it carries
//! metadata. Nothing is decoded: only the container's chunks and blocks are walked, so the
//! host can check an upload without an image library, and a client can strip metadata
//! before it uploads.

mod gif;
mod jpeg;
mod png;
mod read;
mod webp;

/// The image formats the host reads: an expression's ([`EXPRESSION_FORMATS`]) and an
/// avatar's (JPEG too, still only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// PNG, animated (APNG) when it has an `acTL` chunk.
    Png,
    /// GIF87a or GIF89a, animated with more than one image.
    Gif,
    /// WebP (lossy, lossless or extended), animated with the VP8X animation flag.
    Webp,
    /// JPEG, never animated. Avatars only.
    Jpeg,
}

/// The formats a custom emoji or sticker may have.
pub const EXPRESSION_FORMATS: &[Format] = &[Format::Png, Format::Gif, Format::Webp];

impl Format {
    /// The media type this format is stored and served under.
    #[must_use]
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Jpeg => "image/jpeg",
        }
    }

    /// The format a declared media type names: `image/png` and `image/apng` are PNG.
    #[must_use]
    pub fn from_mime(mime: &str) -> Option<Self> {
        match mime.to_ascii_lowercase().as_str() {
            "image/png" | "image/apng" => Some(Self::Png),
            "image/gif" => Some(Self::Gif),
            "image/webp" => Some(Self::Webp),
            "image/jpeg" => Some(Self::Jpeg),
            _ => None,
        }
    }

    /// The format the magic bytes at the start of `bytes` name.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(png::SIGNATURE) {
            Some(Self::Png)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else if bytes.starts_with(jpeg::SIGNATURE) {
            Some(Self::Jpeg)
        } else {
            None
        }
    }
}

/// What an image's header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Its format.
    pub format: Format,
    /// Width in pixels (the canvas, for an animation).
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// More than one frame.
    pub animated: bool,
}

/// Why an image is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    /// Not a format the image may have (PNG, GIF or WebP for an expression), or a media type
    /// that is none of them.
    #[error("not an image of a format taken here")]
    Unsupported,
    /// The bytes are another format than the declared media type.
    #[error("the bytes are not the declared type")]
    Mismatch,
    /// The container is broken: a chunk or block runs past the end, a length disagrees with
    /// the file, bytes follow the end, or a required part is missing.
    #[error("malformed image: {0}")]
    Malformed(&'static str),
    /// It carries metadata (EXIF, XMP, text or comments), which [`strip`] removes.
    #[error("the image carries metadata")]
    Metadata,
}

/// Reads the header of `bytes`, which must be the expression format `mime` names
/// ([`EXPRESSION_FORMATS`]), and walks its container to the end.
///
/// # Errors
/// [`ImageError`].
pub fn inspect(bytes: &[u8], mime: &str) -> Result<ImageInfo, ImageError> {
    inspect_as(bytes, mime, EXPRESSION_FORMATS)
}

/// [`inspect`] for an image that may be any of `formats`: another declared type, or bytes
/// of another format, are [`ImageError::Unsupported`].
///
/// # Errors
/// [`ImageError`].
pub fn inspect_as(bytes: &[u8], mime: &str, formats: &[Format]) -> Result<ImageInfo, ImageError> {
    let known = |f: Format| formats.contains(&f).then_some(f);
    let declared = Format::from_mime(mime)
        .and_then(known)
        .ok_or(ImageError::Unsupported)?;
    let found = Format::sniff(bytes)
        .and_then(known)
        .ok_or(ImageError::Unsupported)?;
    if found != declared {
        return Err(ImageError::Mismatch);
    }
    let info = match found {
        Format::Png => png::inspect(bytes)?,
        Format::Gif => gif::inspect(bytes)?,
        Format::Webp => webp::inspect(bytes)?,
        Format::Jpeg => jpeg::inspect(bytes)?,
    };
    if info.width == 0 || info.height == 0 {
        return Err(ImageError::Malformed("empty canvas"));
    }
    Ok(info)
}

/// `bytes` without its metadata (EXIF, XMP, text chunks, comments and unknown extras), the
/// pixels untouched; what a client sends so [`inspect`] accepts it.
///
/// # Errors
/// [`ImageError::Unsupported`] or [`ImageError::Malformed`].
pub fn strip(bytes: &[u8]) -> Result<Vec<u8>, ImageError> {
    match Format::sniff(bytes).ok_or(ImageError::Unsupported)? {
        Format::Png => png::strip(bytes),
        Format::Gif => gif::strip(bytes),
        Format::Webp => webp::strip(bytes),
        Format::Jpeg => jpeg::strip(bytes),
    }
}
