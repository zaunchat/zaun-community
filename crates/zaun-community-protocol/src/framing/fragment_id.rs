//! [`FragId`]: the id that joins the fragments of one envelope (specification §5.2).

use std::fmt;

use crate::b64;
use crate::ids::{RngError, fill_random};

/// A fragment id: 8 random bytes, unique per sender per connection among open reassemblies.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FragId([u8; 8]);

impl FragId {
    /// Wraps raw bytes (deterministic encoding, tests).
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 8]) -> Self {
        Self(bytes)
    }

    /// A fresh id from the OS CSPRNG.
    ///
    /// # Errors
    /// [`RngError`] when the CSPRNG fails.
    pub fn random() -> Result<Self, RngError> {
        let mut bytes = [0u8; 8];
        fill_random(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 8] {
        &self.0
    }

    /// Strict base64url of exactly [`FRAG_ID_CHARS`](super::FRAG_ID_CHARS) characters.
    #[must_use]
    pub fn from_b64(text: &str) -> Option<Self> {
        b64::decode_array(text).ok().map(Self)
    }

    /// Base64url without padding (11 characters).
    #[must_use]
    pub fn to_b64(&self) -> String {
        b64::encode(&self.0)
    }
}

impl fmt::Debug for FragId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FragId({})", self.to_b64())
    }
}
