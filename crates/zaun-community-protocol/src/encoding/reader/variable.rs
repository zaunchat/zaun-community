//! Variable-length fields: `bytes`, `string`, `option<T>` and `list<T>`.

use super::Reader;
use crate::encoding::DecodeError;

impl<'a> Reader<'a> {
    /// A `u32` length or count, checked against `max` and then against the remaining input
    /// (every element of every list is at least one byte).
    fn length(&mut self, max: usize) -> Result<usize, DecodeError> {
        let len = self.u32()? as usize;
        if len > max {
            return Err(DecodeError::OverLimit { len, max });
        }
        if len > self.input.len() {
            return Err(DecodeError::Truncated {
                needed: len,
                remaining: self.input.len(),
            });
        }
        Ok(len)
    }

    /// Variable `bytes` of at most `max` bytes.
    ///
    /// # Errors
    /// [`DecodeError::OverLimit`] or [`DecodeError::Truncated`].
    pub fn bytes(&mut self, max: usize) -> Result<&'a [u8], DecodeError> {
        let len = self.length(max)?;
        self.fixed(len)
    }

    /// `string` of at most `max` bytes; valid UTF-8, not normalised.
    ///
    /// # Errors
    /// As [`Self::bytes`], or [`DecodeError::InvalidUtf8`].
    pub fn string(&mut self, max: usize) -> Result<&'a str, DecodeError> {
        std::str::from_utf8(self.bytes(max)?).map_err(|_| DecodeError::InvalidUtf8)
    }

    /// `option<T>` with the value read by `f`; tags other than `0x00`/`0x01` are errors.
    ///
    /// # Errors
    /// [`DecodeError::InvalidOptionTag`], or whatever `f` returns.
    pub fn option<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => f(self).map(Some),
            tag => Err(DecodeError::InvalidOptionTag(tag)),
        }
    }

    /// `list<T>` of at most `max` elements, each read by `f`.
    ///
    /// # Errors
    /// [`DecodeError::OverLimit`], [`DecodeError::Truncated`], or whatever `f` returns.
    pub fn list<T>(
        &mut self,
        max: usize,
        mut f: impl FnMut(&mut Self) -> Result<T, DecodeError>,
    ) -> Result<Vec<T>, DecodeError> {
        let count = self.length(max)?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(f(self)?);
        }
        Ok(out)
    }
}
