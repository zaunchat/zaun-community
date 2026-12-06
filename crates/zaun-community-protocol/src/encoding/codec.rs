//! The [`Encode`] and [`Decode`] traits and the top-level conversions.

use super::{DecodeError, EncodeError, Reader, Writer};

/// A type with a canonical encoding (fixed-size or self-limiting).
pub trait Encode {
    /// Appends the canonical encoding.
    ///
    /// # Errors
    /// [`EncodeError`] when a field breaks its limit or rule.
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError>;
}

/// A type with a canonical decoding.
pub trait Decode: Sized {
    /// Reads one value.
    ///
    /// # Errors
    /// [`DecodeError`] for truncated, oversized or invalid input.
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError>;
}

/// Encodes a top-level value.
///
/// # Errors
/// [`EncodeError`] when a field breaks its limit or rule.
pub fn to_bytes<T: Encode + ?Sized>(value: &T) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    value.encode(&mut w)?;
    Ok(w.into_bytes())
}

/// Decodes a top-level value, rejecting trailing bytes.
///
/// # Errors
/// [`DecodeError`] for malformed input or trailing bytes.
pub fn from_bytes<T: Decode>(bytes: &[u8]) -> Result<T, DecodeError> {
    let mut r = Reader::new(bytes);
    let value = T::decode(&mut r)?;
    r.finish()?;
    Ok(value)
}
