//! Transport framing over SimpleX direct connections (specification §5).
//!
//! An envelope's compact JSON text travels as one *whole* frame message (`zaun:1:<json>`) or,
//! when it does not fit the per-message budget, as 2–32 *fragment* messages
//! (`zaun:1f:<frag_id>:<index>:<count>:<chunk>`). [`encode`] produces the messages,
//! [`classify`] recognises an inbound text, and a [`Reassembler`] per connection joins
//! fragments under the bounds of §5.2. Every message emitted costs one SMP message against
//! the in-flight window (§10.5), so [`EncodedFrame::smp_messages`] is what flow control counts.
//!
//! Pure: no I/O, no clock (time is `now_ms`), no randomness (the caller supplies [`FragId`]).

pub mod app_data;
mod encode;
mod parse;
mod reassembly;

use std::fmt;

pub use encode::{EncodeError, EncodedFrame, MIN_BUDGET, encode, escaped_len};
pub use parse::{Fragment, Inbound, classify};
pub use reassembly::{DiscardReason, Pushed, Reassembler};

use crate::b64;
use crate::ids::{RngError, fill_random};

/// Prefix of a whole-envelope message.
pub const WHOLE_PREFIX: &str = "zaun:1:";
/// Prefix of a fragment message.
pub const FRAGMENT_PREFIX: &str = "zaun:1f:";
/// Prefix shared by every protocol message; text without it is not a protocol message (§5.3).
pub const PROTOCOL_PREFIX: &str = "zaun:";
/// Length of an encoded [`FragId`] (8 bytes, base64url without padding).
pub const FRAG_ID_CHARS: usize = 11;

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

    /// Strict base64url of exactly [`FRAG_ID_CHARS`] characters.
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
