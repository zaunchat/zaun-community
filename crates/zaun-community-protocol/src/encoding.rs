//! Canonical binary encoding of signed objects (specification §3.1, ADR-0006).
//!
//! | Type | Encoding |
//! |---|---|
//! | `u8`…`u64` | fixed width, big-endian |
//! | `bool` | `0x00` / `0x01`; anything else is an error |
//! | `bytes[N]` | exactly N bytes |
//! | `bytes`, `string` | `u32` length, then the bytes (strings: valid UTF-8, not normalised) |
//! | `option<T>` | `0x00`, or `0x01` then `T` |
//! | `list<T>` | `u32` count, then each element |
//!
//! Every variable field has a limit, enforced by both the [`Writer`] and the [`Reader`], so a
//! value that encodes also decodes. A length or count is checked against the limit and the
//! remaining input before anything is allocated. There is exactly one encoding per value.

mod error;
mod impls;
mod reader;
mod writer;

pub use error::{DecodeError, EncodeError};
pub use reader::Reader;
pub use writer::Writer;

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

#[cfg(test)]
mod tests;
