//! Strict base64url without padding (specification §2).
//!
//! Decoding rejects padding, characters outside the URL-safe alphabet and non-canonical
//! encodings (non-zero trailing bits). Every binary value in JSON goes through here.

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

const ENGINE: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(false),
);

/// The input is not canonical base64url without padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid base64url")]
pub struct B64Error;

/// Encodes `bytes` as base64url without padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    ENGINE.encode(bytes)
}

/// Decodes canonical base64url without padding.
///
/// # Errors
/// [`B64Error`] for padding, a foreign character or non-zero trailing bits.
pub fn decode(text: &str) -> Result<Vec<u8>, B64Error> {
    ENGINE.decode(text).map_err(|_| B64Error)
}

/// Decodes exactly `N` bytes.
///
/// # Errors
/// [`B64Error`] when the text is not canonical or decodes to another length.
pub fn decode_array<const N: usize>(text: &str) -> Result<[u8; N], B64Error> {
    // Reject by text length first so an oversized input is not decoded.
    if text.len() != encoded_len(N) {
        return Err(B64Error);
    }
    decode(text)?.try_into().map_err(|_| B64Error)
}

/// The length of the unpadded encoding of `n` bytes.
#[must_use]
pub const fn encoded_len(n: usize) -> usize {
    (n * 4).div_ceil(3)
}

/// `#[serde(with = "crate::b64::bytes")]` for a `Vec<u8>` field.
pub mod bytes {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    /// Serializes as base64url.
    ///
    /// # Errors
    /// Never fails beyond the serializer's own errors.
    pub fn serialize<S: Serializer>(value: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::encode(value))
    }

    /// Deserializes strict base64url.
    ///
    /// # Errors
    /// A non-canonical encoding.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        super::decode(&text).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_lengths() {
        for n in 0..70 {
            let data: Vec<u8> = (0..n).map(|i| i as u8).collect();
            let text = encode(&data);
            assert_eq!(text.len(), encoded_len(n));
            assert_eq!(decode(&text).unwrap(), data);
        }
        assert_eq!(encoded_len(16), 22);
        assert_eq!(encoded_len(32), 43);
    }

    #[test]
    fn rejects_padding_alphabet_and_trailing_bits() {
        assert_eq!(decode("AA=="), Err(B64Error));
        assert_eq!(decode("AA+/"), Err(B64Error));
        // "AB" decodes one byte but leaves non-zero trailing bits.
        assert_eq!(decode("AB"), Err(B64Error));
        assert_eq!(decode("AA").unwrap(), vec![0]);
        assert!(decode_array::<16>("AAAAAAAAAAAAAAAAAAAAAA").is_ok());
        assert!(decode_array::<16>("AAAAAAAAAAAAAAAAAAAAA").is_err());
        assert!(decode_array::<16>("AAAAAAAAAAAAAAAAAAAAAAA").is_err());
    }
}
