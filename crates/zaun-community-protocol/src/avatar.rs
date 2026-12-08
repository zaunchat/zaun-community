//! Member avatars (specification §8.3 "Avatars"): their limits and the host's image checks.
//! An avatar is a square picture a member shows in one community; it is uploaded in pieces
//! like an expression image (`member.avatar.upload`), set by its hash (`member.avatar.set`),
//! and fetched by its hash with `expression.fetch`. The header checks are the expressions'
//! ([`crate::expression::inspect_as`]); this module adds the avatar's formats, sizes and
//! shape. The wire types are in [`crate::command::member`] and
//! [`crate::command::object::Avatar`].

use crate::expression::{Format, ImageError, ImageInfo, inspect_as};

/// Largest still avatar, bytes.
pub const STILL_BYTES_MAX: u64 = 256 * 1024;
/// Largest animated avatar, bytes.
pub const ANIMATED_BYTES_MAX: u64 = 1024 * 1024;
/// A still avatar's side, pixels.
pub const STILL_SIDE: (u32, u32) = (64, 512);
/// An animated avatar's side, pixels.
pub const ANIMATED_SIDE: (u32, u32) = (1, 256);
/// The formats of a still avatar: WebP, PNG (not APNG) or JPEG.
pub const STILL_FORMATS: &[Format] = &[Format::Webp, Format::Png, Format::Jpeg];
/// The formats of an animated avatar: WebP or GIF.
pub const ANIMATED_FORMATS: &[Format] = &[Format::Webp, Format::Gif];

/// The byte cap, side range and formats of a still (`false`) or animated avatar.
#[must_use]
pub const fn caps(animated: bool) -> (u64, (u32, u32), &'static [Format]) {
    if animated {
        (ANIMATED_BYTES_MAX, ANIMATED_SIDE, ANIMATED_FORMATS)
    } else {
        (STILL_BYTES_MAX, STILL_SIDE, STILL_FORMATS)
    }
}

/// What a member says of its avatar image (`member.avatar.set`'s `image`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Declared<'a> {
    /// The media type.
    pub mime: &'a str,
    /// Width, pixels.
    pub width: u32,
    /// Height, pixels.
    pub height: u32,
    /// More than one frame.
    pub animated: bool,
}

/// Why an image cannot be this avatar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The header or container is refused, or the format is not one the avatar may have.
    #[error(transparent)]
    Image(#[from] ImageError),
    /// More bytes than the avatar takes.
    #[error("larger than {0} bytes")]
    TooLarge(u64),
    /// The header disagrees with the declared field (`animated`, `width` or `height`).
    #[error("the image is not as declared: {0}")]
    Declared(&'static str),
}

/// The state-free checks of a declared avatar: its media type for its kind, a square side
/// in range. Returns the field at fault.
///
/// # Errors
/// The field name.
pub fn check_declared(d: Declared<'_>) -> Result<(), &'static str> {
    let (_, (min, max), formats) = caps(d.animated);
    if !Format::from_mime(d.mime).is_some_and(|f| formats.contains(&f)) {
        return Err("mime");
    }
    if !(min..=max).contains(&d.width) {
        return Err("width");
    }
    if d.height != d.width {
        return Err("height");
    }
    Ok(())
}

/// Checks `bytes` as the avatar `d` declares: the byte cap of its kind, the header checks of
/// its formats (no metadata), and a header that agrees with `animated`, `width` and
/// `height`. [`check_declared`] is assumed to have passed.
///
/// # Errors
/// [`Refusal`].
pub fn check(bytes: &[u8], d: Declared<'_>) -> Result<ImageInfo, Refusal> {
    let (max_bytes, _, formats) = caps(d.animated);
    if bytes.len() as u64 > max_bytes {
        return Err(Refusal::TooLarge(max_bytes));
    }
    let info = inspect_as(bytes, d.mime, formats)?;
    if info.animated != d.animated {
        return Err(Refusal::Declared("animated"));
    }
    if info.width != d.width {
        return Err(Refusal::Declared("width"));
    }
    if info.height != d.height {
        return Err(Refusal::Declared("height"));
    }
    Ok(info)
}
