//! The canonical encoder.

use super::{Encode, EncodeError};

/// Appends canonical encodings to a buffer. Variable fields take their limit and fail above it,
/// mirroring [`super::Reader`].
#[derive(Debug, Default, Clone)]
pub struct Writer {
    buf: Vec<u8>,
}

fn length(len: usize, max: usize) -> Result<u32, EncodeError> {
    let max = max.min(u32::MAX as usize);
    if len > max {
        return Err(EncodeError::OverLimit { len, max });
    }
    u32::try_from(len).map_err(|_| EncodeError::OverLimit { len, max })
}

impl Writer {
    /// An empty writer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The encoding so far.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// `u8`.
    pub fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    /// `u16`, big-endian.
    pub fn u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// `u32`, big-endian.
    pub fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// `u64`, big-endian.
    pub fn u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// `bool`: `0x00` or `0x01`.
    pub fn bool(&mut self, value: bool) {
        self.buf.push(u8::from(value));
    }

    /// `bytes[N]`: the bytes, no prefix.
    pub fn fixed(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Variable `bytes`: `u32` length, then the bytes.
    ///
    /// # Errors
    /// [`EncodeError::OverLimit`] when longer than `max`.
    pub fn bytes(&mut self, bytes: &[u8], max: usize) -> Result<(), EncodeError> {
        let len = length(bytes.len(), max)?;
        self.u32(len);
        self.fixed(bytes);
        Ok(())
    }

    /// `string`: `u32` byte length, then UTF-8. `max` is in bytes.
    ///
    /// # Errors
    /// [`EncodeError::OverLimit`] when longer than `max` bytes.
    pub fn string(&mut self, text: &str, max: usize) -> Result<(), EncodeError> {
        self.bytes(text.as_bytes(), max)
    }

    /// `option<T>`: `0x00`, or `0x01` then the value written by `f`.
    ///
    /// # Errors
    /// Whatever `f` returns.
    pub fn option<T>(
        &mut self,
        value: Option<&T>,
        f: impl FnOnce(&mut Self, &T) -> Result<(), EncodeError>,
    ) -> Result<(), EncodeError> {
        match value {
            None => {
                self.u8(0);
                Ok(())
            }
            Some(value) => {
                self.u8(1);
                f(self, value)
            }
        }
    }

    /// `list<T>`: `u32` count, then each element written by `f`.
    ///
    /// # Errors
    /// [`EncodeError::OverLimit`] when more than `max` elements, or whatever `f` returns.
    pub fn list<T>(
        &mut self,
        items: &[T],
        max: usize,
        mut f: impl FnMut(&mut Self, &T) -> Result<(), EncodeError>,
    ) -> Result<(), EncodeError> {
        let count = length(items.len(), max)?;
        self.u32(count);
        items.iter().try_for_each(|item| f(self, item))
    }

    /// Writes a value with a canonical encoding.
    ///
    /// # Errors
    /// Whatever the value's encoder returns.
    pub fn put<T: Encode + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        value.encode(self)
    }
}
