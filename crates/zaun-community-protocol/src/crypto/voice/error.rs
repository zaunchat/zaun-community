//! Errors of the voice layer. None of them carries key material.

use crate::encoding::{DecodeError, EncodeError};
use crate::ids::RngError;
use crate::signed::SignedError;

/// A voice key or frame operation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VoiceError {
    /// The OS CSPRNG failed.
    #[error("the random number generator failed")]
    Rng,
    /// A value breaks an encoding rule.
    #[error(transparent)]
    Encode(#[from] EncodeError),
    /// Bytes are not a canonical encoding.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// A member signature does not verify, or signing failed.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// The input has the wrong length.
    #[error("{0} has the wrong length")]
    Length(&'static str),
    /// The voice suite is not one this implementation knows.
    #[error("unknown voice suite {0}")]
    UnknownSuite(u8),
    /// The X-Wing public key is invalid.
    #[error("invalid voice public key")]
    PublicKey,
    /// A signed field does not match what the verifier expects.
    #[error("{0} does not match")]
    Mismatch(&'static str),
    /// HPKE failed: the wrapped key was not made for this recipient or was altered.
    #[error("the wrapped key does not open")]
    Unwrap,
    /// A sealed signal does not open: not made for this participant, from another sender or
    /// altered.
    #[error("the signal does not open")]
    Signal,
    /// The wrapped key's hash is not the one the sender signed for this recipient.
    #[error("the wrapped key is not the one the sender signed")]
    WrappedHash,
    /// The sender-keys message does not name this recipient.
    #[error("not a recipient of these sender keys")]
    NotARecipient,
    /// More recipients than [`super::MAX_RECIPIENTS`], or the same one twice.
    #[error("invalid recipient list")]
    Recipients,
    /// An epoch that is not newer than the one in use.
    #[error("stale epoch")]
    StaleEpoch,
    /// The sender has used every epoch or counter of this voice session; rejoin.
    #[error("keys exhausted; rejoin with a new voice session")]
    Exhausted,
    /// The SFrame header is malformed or not minimally encoded.
    #[error("malformed SFrame header")]
    Header,
    /// No key for the frame's KID.
    #[error("unknown key id")]
    UnknownKid,
    /// The frame's counter was already seen or is older than the replay window.
    #[error("replayed or too old frame")]
    Replay,
    /// The frame does not authenticate.
    #[error("the frame does not open")]
    Open,
    /// Two participants' KIDs collide; the newer one rejoins with a new voice session.
    #[error("key id collision")]
    KidCollision,
    /// The participant is not known (no verified key package).
    #[error("unknown participant")]
    UnknownPeer,
    /// No sender key is active yet.
    #[error("no active sender key")]
    NoSenderKey,
}

impl From<RngError> for VoiceError {
    fn from(_: RngError) -> Self {
        Self::Rng
    }
}
