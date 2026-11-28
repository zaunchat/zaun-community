//! Public key and signature encodings (specification §3.2, §3.4). Only the byte layout and
//! suite check live here; signing and verification are in the `crypto` module.
//!
//! ```text
//! PublicKey = suite u8 ‖ mldsa65_pk [1952] ‖ ed25519_pk [32]    (1 985 B)
//! Signature = suite u8 ‖ mldsa65_sig [3309] ‖ ed25519_sig [64]  (3 374 B)
//! ```

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

use crate::b64;

/// A signature suite (specification §3.2). `0x00` and `0x02`–`0xFF` are rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Suite {
    /// RFC 10073 `id-MLDSA65-Ed25519-SHA512` (OID 1.3.6.1.5.5.7.6.48).
    MlDsa65Ed25519 = 1,
}

impl Suite {
    /// Parses a suite byte.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::MlDsa65Ed25519),
            _ => None,
        }
    }

    /// The suite byte.
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }
}

/// ML-DSA-65 public key length.
pub const MLDSA65_PK_LEN: usize = 1_952;
/// ML-DSA-65 signature length.
pub const MLDSA65_SIG_LEN: usize = 3_309;
/// Ed25519 public key length.
pub const ED25519_PK_LEN: usize = 32;
/// Ed25519 signature length.
pub const ED25519_SIG_LEN: usize = 64;
/// Encoded [`PublicKey`] length.
pub const PUBLIC_KEY_LEN: usize = 1 + MLDSA65_PK_LEN + ED25519_PK_LEN;
/// Encoded [`Signature`] length.
pub const SIGNATURE_LEN: usize = 1 + MLDSA65_SIG_LEN + ED25519_SIG_LEN;

/// The encoding is not a known suite or has the wrong length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyEncodingError {
    /// Suite byte `0x00` or `0x02`–`0xFF`.
    #[error("unknown signature suite {0}")]
    UnknownSuite(u8),
    /// Wrong total length for the suite.
    #[error("wrong length {0}")]
    Length(usize),
}

fn check(bytes: &[u8], len: usize) -> Result<Suite, KeyEncodingError> {
    let first = *bytes.first().ok_or(KeyEncodingError::Length(0))?;
    let suite = Suite::from_byte(first).ok_or(KeyEncodingError::UnknownSuite(first))?;
    if bytes.len() == len {
        Ok(suite)
    } else {
        Err(KeyEncodingError::Length(bytes.len()))
    }
}

macro_rules! encoded {
    ($(#[$doc:meta])* $name:ident, $len:expr, $split:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash)]
        pub struct $name(Box<[u8]>);

        impl $name {
            /// Parses the encoding, checking the suite byte and length.
            ///
            /// # Errors
            /// [`KeyEncodingError`] for an unknown suite or a wrong length.
            pub fn from_bytes(bytes: &[u8]) -> Result<Self, KeyEncodingError> {
                check(bytes, $len)?;
                Ok(Self(bytes.into()))
            }

            /// The full encoding, suite byte first.
            #[must_use]
            pub fn as_bytes(&self) -> &[u8] {
                &self.0
            }

            /// The suite.
            #[must_use]
            pub fn suite(&self) -> Suite {
                // Checked in `from_bytes`; suite 1 is the only one.
                Suite::MlDsa65Ed25519
            }

            /// The ML-DSA-65 component (RFC 10073 serialisation, first part).
            #[must_use]
            pub fn mldsa(&self) -> &[u8] {
                &self.0[1..1 + $split]
            }

            /// The Ed25519 component (RFC 10073 serialisation, second part).
            #[must_use]
            pub fn ed25519(&self) -> &[u8] {
                &self.0[1 + $split..]
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                // Long values: show the suite and a short prefix only.
                let head: String = b64::encode(&self.0[1..13]);
                write!(f, "{}(suite={}, {}…)", stringify!($name), self.0[0], head)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&b64::encode(&self.0))
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                if text.len() != b64::encoded_len($len) {
                    return Err(D::Error::custom(concat!("invalid ", stringify!($name))));
                }
                let bytes = b64::decode(&text).map_err(D::Error::custom)?;
                Self::from_bytes(&bytes).map_err(D::Error::custom)
            }
        }
    };
}

encoded!(
    /// A composite public key (specification §3.4), 1 985 bytes.
    PublicKey, PUBLIC_KEY_LEN, MLDSA65_PK_LEN
);
encoded!(
    /// A composite signature (specification §3.4), 3 374 bytes.
    Signature, SIGNATURE_LEN, MLDSA65_SIG_LEN
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_match_the_specification() {
        assert_eq!(PUBLIC_KEY_LEN, 1_985);
        assert_eq!(SIGNATURE_LEN, 3_374);
    }

    #[test]
    fn suites_zero_and_two_up_are_rejected() {
        for suite in [0u8, 2, 3, 0x7f, 0xff] {
            let mut pk = vec![0u8; PUBLIC_KEY_LEN];
            pk[0] = suite;
            assert_eq!(
                PublicKey::from_bytes(&pk),
                Err(KeyEncodingError::UnknownSuite(suite))
            );
            let mut sig = vec![0u8; SIGNATURE_LEN];
            sig[0] = suite;
            assert_eq!(
                Signature::from_bytes(&sig),
                Err(KeyEncodingError::UnknownSuite(suite))
            );
        }
        let mut pk = vec![0u8; PUBLIC_KEY_LEN];
        pk[0] = 1;
        let key = PublicKey::from_bytes(&pk).unwrap();
        assert_eq!(key.mldsa().len(), MLDSA65_PK_LEN);
        assert_eq!(key.ed25519().len(), ED25519_PK_LEN);
        assert!(PublicKey::from_bytes(&pk[..PUBLIC_KEY_LEN - 1]).is_err());
        assert!(PublicKey::from_bytes(&[]).is_err());
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(serde_json::from_str::<PublicKey>(&json).unwrap(), key);
    }
}
