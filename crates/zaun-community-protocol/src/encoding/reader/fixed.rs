//! Fixed-width reads of the canonical decoder.

use crate::encoding::{Decode, DecodeError};

/// Reads canonical encodings from a byte slice. Lengths and counts are checked against the
/// field's limit and the remaining input before anything is allocated.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    pub(super) input: &'a [u8],
}

impl<'a> Reader<'a> {
    /// A reader over `input`.
    #[must_use]
    pub const fn new(input: &'a [u8]) -> Self {
        Self { input }
    }

    /// Bytes not yet read.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.input.len()
    }

    /// Ends a top-level decode.
    ///
    /// # Errors
    /// [`DecodeError::TrailingBytes`] when input remains.
    pub const fn finish(self) -> Result<(), DecodeError> {
        match self.input.len() {
            0 => Ok(()),
            n => Err(DecodeError::TrailingBytes(n)),
        }
    }

    /// `bytes[n]`: the next `n` bytes.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn fixed(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if n > self.input.len() {
            return Err(DecodeError::Truncated {
                needed: n,
                remaining: self.input.len(),
            });
        }
        let (head, rest) = self.input.split_at(n);
        self.input = rest;
        Ok(head)
    }

    /// `bytes[N]` as an array.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.fixed(N)?);
        Ok(out)
    }

    /// The next byte without consuming it.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn peek_u8(&self) -> Result<u8, DecodeError> {
        self.input.first().copied().ok_or(DecodeError::Truncated {
            needed: 1,
            remaining: 0,
        })
    }

    /// `u8`.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    /// `u16`, big-endian.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        self.array().map(u16::from_be_bytes)
    }

    /// `u32`, big-endian.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_be_bytes)
    }

    /// `u64`, big-endian.
    ///
    /// # Errors
    /// [`DecodeError::Truncated`].
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_be_bytes)
    }

    /// `bool`: only `0x00` and `0x01`.
    ///
    /// # Errors
    /// [`DecodeError::InvalidBool`] or [`DecodeError::Truncated`].
    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(DecodeError::InvalidBool(other)),
        }
    }

    /// Reads a value with a canonical decoding.
    ///
    /// # Errors
    /// Whatever the value's decoder returns.
    pub fn get<T: Decode>(&mut self) -> Result<T, DecodeError> {
        T::decode(self)
    }
}
