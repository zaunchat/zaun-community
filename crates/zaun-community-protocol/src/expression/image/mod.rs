//! Image headers for custom emoji and stickers (specification §8.16): the format from its
//! magic bytes, the size from its header, whether it is animated, and whether it carries
//! metadata. Nothing is decoded: only the container's chunks and blocks are walked, so the
//! host can check an upload without an image library, and a client can strip metadata
//! before it uploads.

mod gif;
mod png;
mod read;
mod webp;

/// The image formats an expression may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// PNG, animated (APNG) when it has an `acTL` chunk.
    Png,
    /// GIF87a or GIF89a, animated with more than one image.
    Gif,
    /// WebP (lossy, lossless or extended), animated with the VP8X animation flag.
    Webp,
}

impl Format {
    /// The media type this format is stored and served under.
    #[must_use]
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    /// The format a declared media type names: `image/png` and `image/apng` are PNG.
    #[must_use]
    pub fn from_mime(mime: &str) -> Option<Self> {
        match mime.to_ascii_lowercase().as_str() {
            "image/png" | "image/apng" => Some(Self::Png),
            "image/gif" => Some(Self::Gif),
            "image/webp" => Some(Self::Webp),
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
    /// Not PNG, GIF or WebP, or a media type that is none of them.
    #[error("not a PNG, GIF or WebP image")]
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

/// Reads the header of `bytes`, which must be the format `mime` names, and walks its
/// container to the end.
///
/// # Errors
/// [`ImageError`].
pub fn inspect(bytes: &[u8], mime: &str) -> Result<ImageInfo, ImageError> {
    let declared = Format::from_mime(mime).ok_or(ImageError::Unsupported)?;
    let found = Format::sniff(bytes).ok_or(ImageError::Unsupported)?;
    if found != declared {
        return Err(ImageError::Mismatch);
    }
    let info = match found {
        Format::Png => png::inspect(bytes)?,
        Format::Gif => gif::inspect(bytes)?,
        Format::Webp => webp::inspect(bytes)?,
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
    }
}
