//! The signed-object contract and verified wrapper (specification §3.3, §3.6).

use super::error::SignedError;
use crate::crypto::{self, Context, SecretKey};
use crate::encoding::{self, Decode, DecodeError, Encode, EncodeError};
use crate::json::SignedJson;
use crate::keys::{PublicKey, Signature};

/// The `format` byte of every v1 signed object.
pub const FORMAT_V1: u8 = 0x01;

/// A signed object type: its canonical encoding (format byte first) and its context.
pub trait SignedObject: Encode + Decode {
    /// The context the verifier supplies for this type (§3.5).
    const CONTEXT: Context;

    /// The canonical bytes `B`.
    ///
    /// # Errors
    /// [`EncodeError`] when a field breaks its rule.
    fn to_bytes(&self) -> Result<Vec<u8>, EncodeError> {
        encoding::to_bytes(self)
    }

    /// Decodes canonical bytes **without verifying** them. Receivers use
    /// [`Signed::verify_and_decode`].
    ///
    /// # Errors
    /// [`DecodeError`] for non-canonical input or a broken field rule.
    fn decode_unverified(bytes: &[u8]) -> Result<Self, DecodeError> {
        encoding::from_bytes(bytes)
    }

    /// Encodes and signs (hedged).
    ///
    /// # Errors
    /// [`SignedError`] when the object does not encode or signing fails.
    fn sign(self, sk: &SecretKey) -> Result<Signed<Self>, SignedError> {
        let bytes = self.to_bytes()?;
        let sig = crypto::sign(sk, Self::CONTEXT, &bytes)?;
        Ok(Signed {
            object: self,
            bytes,
            sig,
        })
    }

    /// Encodes and signs deterministically. **Golden test vectors only.**
    ///
    /// # Errors
    /// [`SignedError`] when the object does not encode or signing fails.
    fn sign_deterministic(self, sk: &SecretKey) -> Result<Signed<Self>, SignedError> {
        let bytes = self.to_bytes()?;
        let sig = crypto::sign_deterministic(sk, Self::CONTEXT, &bytes)?;
        Ok(Signed {
            object: self,
            bytes,
            sig,
        })
    }
}

/// Reads the `format` byte.
pub(super) fn read_format(r: &mut encoding::Reader<'_>) -> Result<(), DecodeError> {
    match r.u8()? {
        FORMAT_V1 => Ok(()),
        other => Err(DecodeError::UnknownFormat(other)),
    }
}

/// A signed object whose signature has been made or verified, with its exact bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed<T> {
    object: T,
    bytes: Vec<u8>,
    sig: Signature,
}

impl<T: SignedObject> Signed<T> {
    /// Verifies `sig` over `bytes` under `key` with `T`'s context, **then** decodes (§3.6).
    ///
    /// # Errors
    /// [`SignedError::Signature`] before any decoding, or [`SignedError::Decode`].
    pub fn verify_and_decode(
        bytes: &[u8],
        sig: &Signature,
        key: &PublicKey,
        min_suite: u8,
    ) -> Result<Self, SignedError> {
        crypto::verify(key, sig, T::CONTEXT, bytes, min_suite)?;
        let object = T::decode_unverified(bytes)?;
        Ok(Self {
            object,
            bytes: bytes.to_vec(),
            sig: sig.clone(),
        })
    }

    /// [`Self::verify_and_decode`] for the JSON form `{bytes, sig}`.
    ///
    /// # Errors
    /// [`SignedError::SignatureEncoding`] for a malformed `sig`, else as `verify_and_decode`.
    pub fn from_json(
        json: &SignedJson,
        key: &PublicKey,
        min_suite: u8,
    ) -> Result<Self, SignedError> {
        let sig = Signature::from_bytes(&json.sig)?;
        Self::verify_and_decode(&json.bytes, &sig, key, min_suite)
    }
}

impl<T> Signed<T> {
    /// The decoded object.
    pub const fn object(&self) -> &T {
        &self.object
    }

    /// The decoded object, consuming the wrapper.
    pub fn into_object(self) -> T {
        self.object
    }

    /// The canonical bytes `B`.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The signature.
    pub const fn signature(&self) -> &Signature {
        &self.sig
    }

    /// `SHA3-256(B)`: the object's identity (never the signature, §3.2).
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        crypto::content_hash(&self.bytes)
    }

    /// The JSON form `{bytes, sig}` (§3.6).
    #[must_use]
    pub fn to_json(&self) -> SignedJson {
        SignedJson {
            bytes: self.bytes.clone(),
            sig: self.sig.as_bytes().to_vec(),
        }
    }
}

impl<T> From<Signed<T>> for SignedJson {
    fn from(signed: Signed<T>) -> Self {
        Self {
            bytes: signed.bytes,
            sig: signed.sig.as_bytes().to_vec(),
        }
    }
}
