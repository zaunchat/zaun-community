//! `SignedRootRotation`: a rotation with the signatures of the old and the new root key.

use serde::{Deserialize, Serialize};

use super::RootRotation;
use crate::crypto::{self, Context, SecretKey, SignError};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::keys::{KeyEncodingError, SIGNATURE_LEN, Signature};
use crate::limits::MAX_CANONICAL_FIELD;
use crate::signed::error::SignedError;
use crate::signed::object::{SignedObject, read_format};

/// A rotation with both signatures, unverified (verify with [`super::verify_chain`]).
///
/// JSON: `{bytes, sig_old, sig_new}`; canonical: `bytes ‖ sig_old ‖ sig_new`, each as `bytes`
/// (§3.1, `u32` length prefix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRootRotation {
    /// Canonical bytes of the [`RootRotation`].
    #[serde(with = "crate::b64::bytes")]
    pub bytes: Vec<u8>,
    /// Signature by `old_root`.
    pub sig_old: Signature,
    /// Signature by `new_root`.
    pub sig_new: Signature,
}

fn read_signature(r: &mut Reader<'_>, field: &'static str) -> Result<Signature, DecodeError> {
    // SPEC: §4.6 encodes each signature as variable `bytes`; their only valid length is the
    // §3.4 encoding of a known suite, so that is the limit.
    let bytes = r.bytes(SIGNATURE_LEN)?;
    Signature::from_bytes(bytes).map_err(|e| match e {
        KeyEncodingError::UnknownSuite(s) => DecodeError::UnknownSuite(s),
        KeyEncodingError::Length(_) => DecodeError::Invalid(field),
    })
}

impl Encode for SignedRootRotation {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.bytes(&self.bytes, MAX_CANONICAL_FIELD)?;
        w.bytes(self.sig_old.as_bytes(), SIGNATURE_LEN)?;
        w.bytes(self.sig_new.as_bytes(), SIGNATURE_LEN)
    }
}

impl Decode for SignedRootRotation {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            bytes: r.bytes(MAX_CANONICAL_FIELD)?.to_vec(),
            sig_old: read_signature(r, "sig_old")?,
            sig_new: read_signature(r, "sig_new")?,
        })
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

    /// Encodes `rotation` once and signs it (hedged) with the retiring key `old` and the new
    /// key `new`, proving possession of both.
    ///
    /// # Errors
    /// [`SignedError`] when the rotation does not encode or signing fails.
    pub fn sign(
        rotation: &RootRotation,
        old: &SecretKey,
        new: &SecretKey,
    ) -> Result<Self, SignedError> {
        Self::sign_with(rotation, old, new, crypto::sign)
    }

    /// As [`Self::sign`], deterministically. **Golden test vectors only.**
    ///
    /// # Errors
    /// [`SignedError`] when the rotation does not encode or signing fails.
    pub fn sign_deterministic(
        rotation: &RootRotation,
        old: &SecretKey,
        new: &SecretKey,
    ) -> Result<Self, SignedError> {
        Self::sign_with(rotation, old, new, crypto::sign_deterministic)
    }

    fn sign_with(
        rotation: &RootRotation,
        old: &SecretKey,
        new: &SecretKey,
        sign: SignFn,
    ) -> Result<Self, SignedError> {
        let bytes = rotation.to_bytes()?;
        let ctx = RootRotation::CONTEXT;
        Ok(Self {
            sig_old: sign(old, ctx, &bytes)?,
            sig_new: sign(new, ctx, &bytes)?,
            bytes,
        })
    }
}
