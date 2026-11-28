//! Encoding and decoding errors.

/// The input is not a canonical encoding (specification §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// A fixed field, length or count needs more bytes than remain.
    #[error("truncated: need {needed} bytes, {remaining} remain")]
    Truncated {
        /// Bytes the field needs.
        needed: usize,
        /// Bytes left in the input.
        remaining: usize,
    },
    /// Bytes after the top-level object.
    #[error("{0} trailing bytes")]
    TrailingBytes(usize),
    /// A `bool` byte other than `0x00` or `0x01`.
    #[error("invalid bool byte {0}")]
    InvalidBool(u8),
    /// An `option` tag other than `0x00` or `0x01`.
    #[error("invalid option tag {0}")]
    InvalidOptionTag(u8),
    /// A length or count above the field's limit.
    #[error("length {len} exceeds the limit {max}")]
    OverLimit {
        /// The declared length or count.
        len: usize,
        /// The field's limit.
        max: usize,
    },
    /// A `string` that is not valid UTF-8.
    #[error("invalid UTF-8")]
    InvalidUtf8,
    /// An unknown `format` byte.
    #[error("unknown format byte {0}")]
    UnknownFormat(u8),
    /// An unknown `suite` byte (`0x00`, `0x02`–`0xFF`).
    #[error("unknown suite byte {0}")]
    UnknownSuite(u8),
    /// A field breaks a rule of its object (the field name).
    #[error("invalid field `{0}`")]
    Invalid(&'static str),
}

/// A value cannot be encoded canonically: it would not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    /// A length or count above the field's limit.
    #[error("length {len} exceeds the limit {max}")]
    OverLimit {
        /// The value's length or count.
        len: usize,
        /// The field's limit.
        max: usize,
    },
    /// A field breaks a rule of its object (the field name).
    #[error("invalid field `{0}`")]
    Invalid(&'static str),
}
