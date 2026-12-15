//! Banners (specification §8.3 "Profiles", §8.1 "Community pictures"): the wide picture a
//! member shows in one community (`member.profile.set`) and the one a community shows
//! (`community.update`). A banner is three times as wide as it is high; it is uploaded in
//! pieces like an avatar, set by its hash and fetched by its hash with `expression.fetch`.
//! The header checks are the avatars' ([`crate::avatar`]); this module adds the banner's
//! sizes and shape. On the wire a banner is an [`Avatar`](crate::command::object::Avatar)
//! object and its declaration an [`AvatarImage`](crate::command::member::AvatarImage).

use crate::avatar::{ANIMATED_FORMATS, Declared, Refusal, STILL_FORMATS};
use crate::expression::{Format, ImageInfo, inspect_as};

/// Largest still banner, bytes.
pub const STILL_BYTES_MAX: u64 = 512 * 1024;
/// Largest animated banner, bytes (the largest image the expression store keeps).
pub const ANIMATED_BYTES_MAX: u64 = 1024 * 1024;
/// A still banner's width, pixels; its height is a third of it.
pub const STILL_WIDTH: (u32, u32) = (300, 1500);
/// An animated banner's width, pixels; its height is a third of it.
pub const ANIMATED_WIDTH: (u32, u32) = (300, 960);
/// Width : height.
pub const ASPECT: u32 = 3;
/// The focus point a banner without `banner_focus` has: its middle.
pub const FOCUS_DEFAULT: u8 = 50;

/// A requested focus point (`banner_focus`, the vertical position of the part shown when a
/// banner is cropped to a wider strip, in percent from the top) clamped to 0–100.
#[must_use]
pub fn clamp_focus(requested: i64) -> u8 {
    u8::try_from(requested.clamp(0, 100)).unwrap_or(FOCUS_DEFAULT)
}

/// The byte cap, width range and formats of a still (`false`) or animated banner.
#[must_use]
pub const fn caps(animated: bool) -> (u64, (u32, u32), &'static [Format]) {
    if animated {
        (ANIMATED_BYTES_MAX, ANIMATED_WIDTH, ANIMATED_FORMATS)
    } else {
        (STILL_BYTES_MAX, STILL_WIDTH, STILL_FORMATS)
    }
}

/// The state-free checks of a declared banner: its media type for its kind, a width in range
/// (a multiple of 3) and a height of exactly a third of it. Returns the field at fault.
///
/// # Errors
/// The field name.
pub fn check_declared(d: Declared<'_>) -> Result<(), &'static str> {
    let (_, (min, max), formats) = caps(d.animated);
    if !Format::from_mime(d.mime).is_some_and(|f| formats.contains(&f)) {
        return Err("mime");
    }
    if !(min..=max).contains(&d.width) || !d.width.is_multiple_of(ASPECT) {
        return Err("width");
    }
    if d.height.checked_mul(ASPECT) != Some(d.width) {
        return Err("height");
    }
    Ok(())
}

/// Checks `bytes` as the banner `d` declares: the byte cap of its kind, the header checks of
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
