//! Direct-message requests between members (ADR-0025): the request's one-time key and the
//! sealed link that answers it.
//!
//! A member asks another for a direct message through the community's host. The two become an
//! ordinary SimpleX contact, so the recipient's one-time SimpleX invitation link must reach the
//! requester and nobody else: whoever joins a one-time link first wins, and the host relays
//! both messages.
//!
//! ```text
//! requester: key = DmRequestKey::generate()            (X-Wing, kept until answered)
//!            sig = sign(member key, ctx zaun/v1/dm-request, header)
//!            dm.request.send { kem_pk = key.public, sig }
//! recipient: verify sig with the requester's member key, then on Accept:
//!            wire = format ‖ HPKE-seal(kem_pk, info = label ‖ header, aad = header, link)
//!                   ‖ sign(member key, ctx zaun/v1/dm-link, header ‖ enc ‖ ct)
//!            dm.request.accept { sealed_link = wire }
//! requester: verify the recipient's signature, open with key, join the link.
//! ```
//!
//! Header (canonical, fixed width, [`DM_HEADER_LEN`] bytes):
//!
//! | # | Field | Encoding |
//! |---|---|---|
//! | 1 | format | `u8` = `0x01` |
//! | 2 | `community_id` | `bytes[32]` |
//! | 3 | `from` (the requester) | `bytes[16]` |
//! | 4 | `to` (the recipient) | `bytes[16]` |
//! | 5 | `kem_pk` | `bytes[32]`, `SHA3-256` of the request's X-Wing public key |
//!
//! Every field names both people and the request's key, so neither signature can be moved to
//! another pair, another community or another request. The host can drop or delay a request,
//! but it cannot read the link, use it, or swap in its own without a member key.

use std::fmt;

use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use zeroize::Zeroizing;

use crate::crypto::rng::Predrawn;
use crate::crypto::voice::{KEM_CIPHERTEXT_LEN, KEM_PUBLIC_LEN, TAG_LEN};
use crate::crypto::{self, Context, SecretKey};
use crate::ids::{CommunityId, MemberId, RngError, fill_random};
use crate::keys::{PublicKey, SIGNATURE_LEN, Signature};
use crate::signed::SignedError;

const FORMAT: u8 = 0x01;
const LINK_LABEL: &[u8] = b"zaun/v1/dm-link";

/// The signed header (see the module table): 97 bytes.
pub const DM_HEADER_LEN: usize = 1 + 32 + 16 + 16 + 32;
/// The length of a request's X-Wing public key (`dm.request.send` `kem_pk`).
pub const DM_KEM_PUBLIC_LEN: usize = KEM_PUBLIC_LEN;
/// The longest link one answer seals, in bytes (a SimpleX invitation, short or full).
pub const DM_LINK_MAX: usize = 4_096;
/// Bytes a sealed link adds to the link: format, X-Wing `enc`, AEAD tag and signature.
pub const DM_SEALED_OVERHEAD: usize = 1 + KEM_CIPHERTEXT_LEN + TAG_LEN + SIGNATURE_LEN;
/// The largest `dm.request.accept` `sealed_link`.
pub const DM_SEALED_LINK_MAX: usize = DM_LINK_MAX + DM_SEALED_OVERHEAD;

const ENC_AT: usize = 1;
const CT_AT: usize = ENC_AT + KEM_CIPHERTEXT_LEN;

type XWingSecret = <XWing as Kem>::PrivateKey;
type XWingPublic = <XWing as Kem>::PublicKey;

/// A direct-message request or its answer failed. Carries no key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DmLinkError {
    /// The OS CSPRNG failed.
    #[error("the random number generator failed")]
    Rng,
    /// The input has the wrong length.
    #[error("{0} has the wrong length")]
    Length(&'static str),
    /// The format byte is not one this implementation knows.
    #[error("unknown format {0}")]
    Format(u8),
    /// The X-Wing public key is invalid.
    #[error("invalid request key")]
    PublicKey,
    /// A member signature does not verify, or signing failed.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// HPKE failed to seal.
    #[error("the link could not be sealed")]
    Seal,
    /// The sealed link does not open: not made for this request's key, or altered.
    #[error("the link does not open")]
    Open,
    /// The opened link is not UTF-8.
    #[error("the link is not text")]
    Text,
}

impl From<RngError> for DmLinkError {
    fn from(_: RngError) -> Self {
        Self::Rng
    }
}

/// A request's X-Wing key pair. The requester keeps the 32-byte seed (sealed, with its other
/// secrets) until the request is answered, cancelled or expires, then forgets it.
pub struct DmRequestKey {
    seed: Zeroizing<[u8; 32]>,
    secret: XWingSecret,
    public: [u8; DM_KEM_PUBLIC_LEN],
}

impl DmRequestKey {
    /// A fresh key pair from the OS CSPRNG.
    ///
    /// # Errors
    /// [`DmLinkError::Rng`] when the CSPRNG fails.
    pub fn generate() -> Result<Self, DmLinkError> {
        let mut seed = Zeroizing::new([0u8; 32]);
        fill_random(seed.as_mut())?;
        Self::from_seed(&seed)
    }

    /// The key pair of a seed kept from [`Self::seed`].
    ///
    /// # Errors
    /// [`DmLinkError::PublicKey`] if the derived public key does not re-parse (never expected).
    pub fn from_seed(seed: &[u8; 32]) -> Result<Self, DmLinkError> {
        let secret = XWingSecret::from_bytes(seed).map_err(|_| DmLinkError::PublicKey)?;
        let public: [u8; DM_KEM_PUBLIC_LEN] = XWing::sk_to_pk(&secret)
            .to_bytes()
            .as_slice()
            .try_into()
            .map_err(|_| DmLinkError::PublicKey)?;
        Ok(Self {
            seed: Zeroizing::new(*seed),
            secret,
            public,
        })
    }

    /// The seed, to keep until the request is answered.
    #[must_use]
    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    /// The public key, sent as `dm.request.send` `kem_pk`.
    #[must_use]
    pub const fn public_key(&self) -> &[u8; DM_KEM_PUBLIC_LEN] {
        &self.public
    }
}

impl fmt::Debug for DmRequestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = crypto::content_hash(&self.public);
        write!(f, "DmRequestKey(sha3:{})", crate::b64::encode(&h[..8]))
    }
}

fn parse_public(kem_pk: &[u8]) -> Result<XWingPublic, DmLinkError> {
    if kem_pk.len() != DM_KEM_PUBLIC_LEN {
        return Err(DmLinkError::Length("kem_pk"));
    }
    XWingPublic::from_bytes(kem_pk).map_err(|_| DmLinkError::PublicKey)
}

/// Who asks whom, in which community: the request's route, which both signatures name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmRoute {
    /// The community the request was made in.
    pub community: CommunityId,
    /// The requester.
    pub from: MemberId,
    /// The recipient.
    pub to: MemberId,
}

impl DmRoute {
    /// The header for a request whose key is `kem_pk`.
    #[must_use]
    pub fn header(&self, kem_pk: &[u8]) -> [u8; DM_HEADER_LEN] {
        let mut h = [0u8; DM_HEADER_LEN];
        h[0] = FORMAT;
        h[1..33].copy_from_slice(self.community.as_bytes());
        h[33..49].copy_from_slice(self.from.as_bytes());
        h[49..65].copy_from_slice(self.to.as_bytes());
        h[65..].copy_from_slice(&crypto::content_hash(kem_pk));
        h
    }

    /// The requester's signature over the request (`dm.request.send` `sig`).
    ///
    /// # Errors
    /// [`DmLinkError::Length`]/[`DmLinkError::PublicKey`] for a bad key, or a signing failure.
    pub fn sign_request(
        &self,
        member_key: &SecretKey,
        kem_pk: &[u8],
    ) -> Result<Signature, DmLinkError> {
        parse_public(kem_pk)?;
        crypto::sign(member_key, Context::DmRequest, &self.header(kem_pk))
            .map_err(|e| DmLinkError::Signed(e.into()))
    }

    /// Checks the requester's signature with its member key.
    ///
    /// # Errors
    /// [`DmLinkError::Signed`] when it does not verify; [`DmLinkError::Length`] or
    /// [`DmLinkError::PublicKey`] for a bad key or signature encoding.
    pub fn verify_request(
        &self,
        from_key: &PublicKey,
        kem_pk: &[u8],
        sig: &[u8],
        min_suite: u8,
    ) -> Result<(), DmLinkError> {
        parse_public(kem_pk)?;
        let sig = Signature::from_bytes(sig).map_err(|e| DmLinkError::Signed(e.into()))?;
        crypto::verify(
            from_key,
            &sig,
            Context::DmRequest,
            &self.header(kem_pk),
            min_suite,
        )
        .map_err(|e| DmLinkError::Signed(e.into()))
    }

    /// The recipient's answer: `link` sealed to the request's key and signed with the
    /// recipient's member key (`dm.request.accept` `sealed_link`).
    ///
    /// # Errors
    /// [`DmLinkError::Length`] for an empty or too long link or a bad key,
    /// [`DmLinkError::Rng`], [`DmLinkError::Seal`], or a signing failure.
    pub fn seal_link(
        &self,
        member_key: &SecretKey,
        kem_pk: &[u8],
        link: &str,
    ) -> Result<Vec<u8>, DmLinkError> {
        if link.is_empty() || link.len() > DM_LINK_MAX {
            return Err(DmLinkError::Length("link"));
        }
        let to = parse_public(kem_pk)?;
        let header = self.header(kem_pk);
        let mut rng = Predrawn::new()?;
        let (enc, ct) = hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha256, XWing>(
            &OpModeS::Base,
            &to,
            &info(&header),
            link.as_bytes(),
            &header,
            &mut rng,
        )
        .map_err(|_| DmLinkError::Seal)?;
        let mut out = Vec::with_capacity(DM_SEALED_OVERHEAD + link.len());
        out.push(FORMAT);
        out.extend_from_slice(&enc.to_bytes());
        out.extend_from_slice(&ct);
        let sig = crypto::sign(
            member_key,
            Context::DmLink,
            &signed_message(&header, &out[ENC_AT..]),
        )
        .map_err(|e| DmLinkError::Signed(e.into()))?;
        out.extend_from_slice(sig.as_bytes());
        Ok(out)
    }

    /// Checks a sealed link's form and the recipient's signature without opening it (what the
    /// host can check).
    ///
    /// # Errors
    /// [`DmLinkError::Length`], [`DmLinkError::Format`] or [`DmLinkError::Signed`].
    pub fn verify_link(
        &self,
        to_key: &PublicKey,
        kem_pk: &[u8],
        wire: &[u8],
        min_suite: u8,
    ) -> Result<(), DmLinkError> {
        if wire.len() <= DM_SEALED_OVERHEAD || wire.len() > DM_SEALED_LINK_MAX {
            return Err(DmLinkError::Length("sealed_link"));
        }
        if wire[0] != FORMAT {
            return Err(DmLinkError::Format(wire[0]));
        }
        let header = self.header(kem_pk);
        let (sealed, sig) = wire.split_at(wire.len() - SIGNATURE_LEN);
        let sig = Signature::from_bytes(sig).map_err(|e| DmLinkError::Signed(e.into()))?;
        crypto::verify(
            to_key,
            &sig,
            Context::DmLink,
            &signed_message(&header, &sealed[ENC_AT..]),
            min_suite,
        )
        .map_err(|e| DmLinkError::Signed(e.into()))
    }

    /// Opens the answer to a request made with `key`: checks the recipient's signature under
    /// `to_key` first, then opens it.
    ///
    /// # Errors
    /// As [`Self::verify_link`], then [`DmLinkError::Open`] or [`DmLinkError::Text`].
    pub fn open_link(
        &self,
        key: &DmRequestKey,
        to_key: &PublicKey,
        wire: &[u8],
        min_suite: u8,
    ) -> Result<String, DmLinkError> {
        self.verify_link(to_key, key.public_key(), wire, min_suite)?;
        let header = self.header(key.public_key());
        let sealed = &wire[..wire.len() - SIGNATURE_LEN];
        let enc = <XWing as Kem>::EncappedKey::from_bytes(&sealed[ENC_AT..CT_AT])
            .map_err(|_| DmLinkError::Open)?;
        let plain = Zeroizing::new(
            hpke::single_shot_open::<AesGcm256, HkdfSha256, XWing>(
                &OpModeR::Base,
                &key.secret,
                &enc,
                &info(&header),
                &sealed[CT_AT..],
                &header,
            )
            .map_err(|_| DmLinkError::Open)?,
        );
        String::from_utf8(plain.to_vec()).map_err(|_| DmLinkError::Text)
    }
}

fn info(header: &[u8; DM_HEADER_LEN]) -> Vec<u8> {
    let mut v = Vec::with_capacity(LINK_LABEL.len() + DM_HEADER_LEN);
    v.extend_from_slice(LINK_LABEL);
    v.extend_from_slice(header);
    v
}

fn signed_message(header: &[u8; DM_HEADER_LEN], sealed: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(DM_HEADER_LEN + sealed.len());
    v.extend_from_slice(header);
    v.extend_from_slice(sealed);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::SecretKey;

    fn route() -> DmRoute {
        DmRoute {
            community: CommunityId::from_bytes([7; 32]),
            from: MemberId::from_bytes([1; 16]),
            to: MemberId::from_bytes([2; 16]),
        }
    }

    fn keys() -> (SecretKey, SecretKey) {
        (
            SecretKey::generate().unwrap(),
            SecretKey::generate().unwrap(),
        )
    }

    const LINK: &str = "https://simplex.chat/i#abcdefghijklmnopqrstuvwxyz0123456789";

    #[test]
    fn a_request_round_trips() {
        let (a, b) = keys();
        let r = route();
        let key = DmRequestKey::generate().unwrap();
        let sig = r.sign_request(&a, key.public_key()).unwrap();
        r.verify_request(&a.public_key(), key.public_key(), sig.as_bytes(), 1)
            .unwrap();
        let wire = r.seal_link(&b, key.public_key(), LINK).unwrap();
        r.verify_link(&b.public_key(), key.public_key(), &wire, 1)
            .unwrap();
        // Kept and restored, as the requester does between sending and the answer.
        let kept = DmRequestKey::from_seed(key.seed()).unwrap();
        assert_eq!(kept.public_key(), key.public_key());
        assert_eq!(r.open_link(&kept, &b.public_key(), &wire, 1).unwrap(), LINK);
    }

    #[test]
    fn signatures_bind_the_pair_and_the_key() {
        let (a, b) = keys();
        let r = route();
        let key = DmRequestKey::generate().unwrap();
        let sig = r.sign_request(&a, key.public_key()).unwrap();
        let swapped = DmRoute {
            from: r.to,
            to: r.from,
            ..r
        };
        assert!(
            swapped
                .verify_request(&a.public_key(), key.public_key(), sig.as_bytes(), 1)
                .is_err()
        );
        let other = DmRequestKey::generate().unwrap();
        assert!(
            r.verify_request(&a.public_key(), other.public_key(), sig.as_bytes(), 1)
                .is_err()
        );
        assert!(
            r.verify_request(&b.public_key(), key.public_key(), sig.as_bytes(), 1)
                .is_err()
        );
    }

    #[test]
    fn only_the_recipients_answer_opens() {
        let (a, b) = keys();
        let r = route();
        let key = DmRequestKey::generate().unwrap();
        // The host (or anyone else) seals its own link to the request's key: the signature
        // is not the recipient's, so it is refused before opening.
        let host = SecretKey::generate().unwrap();
        let forged = r.seal_link(&host, key.public_key(), LINK).unwrap();
        assert!(r.open_link(&key, &b.public_key(), &forged, 1).is_err());
        // An answer to another request's key does not open with this one.
        let other = DmRequestKey::generate().unwrap();
        let wire = r.seal_link(&b, other.public_key(), LINK).unwrap();
        assert!(r.open_link(&key, &b.public_key(), &wire, 1).is_err());
        // A flipped byte breaks the signature.
        let mut wire = r.seal_link(&b, key.public_key(), LINK).unwrap();
        wire[ENC_AT + 3] ^= 1;
        assert!(r.open_link(&key, &b.public_key(), &wire, 1).is_err());
        let _ = a;
    }

    #[test]
    fn lengths_are_checked() {
        let (_, b) = keys();
        let r = route();
        let key = DmRequestKey::generate().unwrap();
        assert_eq!(
            r.seal_link(&b, key.public_key(), ""),
            Err(DmLinkError::Length("link"))
        );
        let long = "a".repeat(DM_LINK_MAX + 1);
        assert!(r.seal_link(&b, key.public_key(), &long).is_err());
        assert!(r.seal_link(&b, &[0; 10], LINK).is_err());
        let wire = r
            .seal_link(&b, key.public_key(), &"a".repeat(DM_LINK_MAX))
            .unwrap();
        assert_eq!(wire.len(), DM_SEALED_LINK_MAX);
    }
}
