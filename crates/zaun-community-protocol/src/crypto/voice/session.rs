//! The voice session id: 16 random bytes a member draws on every join.

use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::b64;
use crate::ids::{RngError, fill_random};

/// One participation in a voice channel. A member draws a fresh one on every join, so KIDs and
/// epochs never repeat across joins.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoiceSessionId([u8; 16]);

impl VoiceSessionId {
    /// Length in bytes.
    pub const LEN: usize = 16;

    /// A fresh, non-zero session id.
    ///
    /// # Errors
    /// [`RngError`] when the CSPRNG fails.
    pub fn random() -> Result<Self, RngError> {
        loop {
            let mut bytes = [0u8; 16];
            fill_random(&mut bytes)?;
            if bytes != [0u8; 16] {
                return Ok(Self(bytes));
            }
        }
    }

    /// Wraps raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Unpadded base64url, like every other id.
    #[must_use]
    pub fn to_b64(&self) -> String {
        b64::encode(&self.0)
    }

    /// Parses unpadded base64url.
    ///
    /// # Errors
    /// [`b64::B64Error`] for bad text or the wrong length.
    pub fn from_b64(text: &str) -> Result<Self, b64::B64Error> {
        b64::decode_array(text).map(Self)
    }
}

impl fmt::Debug for VoiceSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VoiceSessionId({})", self.to_b64())
    }
}

impl Serialize for VoiceSessionId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_b64())
    }
}

impl<'de> Deserialize<'de> for VoiceSessionId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Self::from_b64(&text).map_err(|_| D::Error::custom("invalid VoiceSessionId"))
    }
}
