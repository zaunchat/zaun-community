//! `SignedRootRotation`: a rotation with the signature of the new (revealed) root key.

use serde::{Deserialize, Serialize};

use super::RootRotation;
use crate::crypto::{self, Context, SecretKey, SignError};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::keys::{KeyEncodingError, PublicKey, SIGNATURE_LEN, Signature};
use crate::limits::MAX_CANONICAL_FIELD;
use crate::signed::error::SignedError;
use crate::signed::object::{SignedObject, read_format};

/// Bytes before `new_root` (field 5): `format`, `community_id`, `rotation_seq`, `old_root`.
const NEW_ROOT_OFFSET: usize = 32 + 8 + crate::keys::PUBLIC_KEY_LEN;

/// A rotation with its signature, unverified (verify with [`super::verify_chain`]).
///
/// JSON: `{bytes, sig}`; canonical: `bytes ‖ sig`, each as `bytes` (§3.1, `u32` length
/// prefix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRootRotation {
    /// Canonical bytes of the [`RootRotation`].
    #[serde(with = "crate::b64::bytes")]
    pub bytes: Vec<u8>,
    /// Signature by `new_root`.
    pub sig: Signature,
}

impl Encode for SignedRootRotation {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.bytes(&self.bytes, MAX_CANONICAL_FIELD)?;
        w.bytes(self.sig.as_bytes(), SIGNATURE_LEN)
    }
}

impl Decode for SignedRootRotation {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let bytes = r.bytes(MAX_CANONICAL_FIELD)?.to_vec();
        // SPEC: §4.6 encodes the signature as variable `bytes`; its only valid length is the
        // §3.4 encoding of a known suite, so that is the limit.
        let sig = Signature::from_bytes(r.bytes(SIGNATURE_LEN)?).map_err(|e| match e {
            KeyEncodingError::UnknownSuite(s) => DecodeError::UnknownSuite(s),
            KeyEncodingError::Length(_) => DecodeError::Invalid("sig"),
        })?;
        Ok(Self { bytes, sig })
    }
}

type SignFn = fn(&SecretKey, Context, &[u8]) -> Result<Signature, SignError>;

impl SignedRootRotation {
    /// The **claimed** `rotation_seq` (field 3), read from the unverified `bytes` at its fixed
    /// offset (after `format` and `community_id`); nothing else is decoded. It only places
    /// the link in a candidate chain, which [`super::verify_chain`] then verifies.
    ///
    /// # Errors
    /// [`DecodeError`] when the bytes are too short or the format is unknown.
    pub fn claimed_seq(&self) -> Result<u64, DecodeError> {
        let mut r = Reader::new(&self.bytes);
        read_format(&mut r)?;
        r.fixed(32)?;
        r.u64()
    }

    /// The **claimed** signer, `new_root` (field 5), read from the unverified `bytes` at its
    /// fixed offset (byte 2 026). [`super::verify_chain`] trusts it only after its
    /// `next_root_hash` equals the commitment in force, and verifies the signature under it
    /// before decoding the rest (§3.6).
    ///
    /// # Errors
    /// [`DecodeError`] when the bytes are too short or the key has an unknown suite.
    pub fn claimed_new_root(&self) -> Result<PublicKey, DecodeError> {
        let mut r = Reader::new(&self.bytes);
        read_format(&mut r)?;
        r.fixed(NEW_ROOT_OFFSET)?;
        r.get()
    }

    /// Encodes `rotation` once and signs it (hedged) with the new root key `new`, the key the
    /// commitment in force names (pre-rotation, §4.6). The retiring key does not sign.
    ///
    /// # Errors
    /// [`SignedError`] when the rotation does not encode or signing fails.
    pub fn sign(rotation: &RootRotation, new: &SecretKey) -> Result<Self, SignedError> {
        Self::sign_with(rotation, new, crypto::sign)
    }

    /// As [`Self::sign`], deterministically. **Golden test vectors only.**
    ///
    /// # Errors
    /// [`SignedError`] when the rotation does not encode or signing fails.
    pub fn sign_deterministic(
        rotation: &RootRotation,
        new: &SecretKey,
    ) -> Result<Self, SignedError> {
        Self::sign_with(rotation, new, crypto::sign_deterministic)
    }

    fn sign_with(
        rotation: &RootRotation,
        new: &SecretKey,
        sign: SignFn,
    ) -> Result<Self, SignedError> {
        let bytes = rotation.to_bytes()?;
        Ok(Self {
            sig: sign(new, RootRotation::CONTEXT, &bytes)?,
            bytes,
        })
    }
}
