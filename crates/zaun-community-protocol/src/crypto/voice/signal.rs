//! Sealed signalling (ADR-0018 §6, ctx `zaun/v1/voice-signal`): what one participant says to
//! another through `voice.signal` (SDP, ICE candidates, "keys installed"), sealed to the
//! target's key package so the relaying host never reads it, and signed by the sender's member
//! key so the host cannot forge it.
//!
//! The payload is sealed with HPKE (RFC 9180) base mode, the suite of the sender keys (X-Wing,
//! HKDF-SHA256, AES-256-GCM). X-Wing has no authenticated mode, so the sender then signs the
//! header and the whole HPKE output with its member key (encrypt-then-sign). Both parties are
//! named on both layers: the HPKE `info` names the sender, and the signature names the target,
//! so a signal can neither be re-signed by another member nor turned to another target.
//!
//! Header (canonical, fixed width, [`SIGNAL_HEADER_LEN`] bytes):
//!
//! | # | Field | Encoding |
//! |---|---|---|
//! | 1 | format | `u8` = `0x01` |
//! | 2 | suite | `u8` = [`SUITE_V1`] |
//! | 3 | `community_id` | `bytes[32]` |
//! | 4 | `channel_id` | `bytes[16]` |
//! | 5 | `sender_member` | `bytes[16]` |
//! | 6 | `sender_session` | `bytes[16]`, the key package's voice session |
//! | 7 | `sender_package` | `bytes[32]`, `SHA3-256` of the sender's key package bytes |
//! | 8 | `target_member` | `bytes[16]` |
//! | 9 | `target_session` | `bytes[16]`, the key package's voice session |
//! | 10 | `target_package` | `bytes[32]`, `SHA3-256` of the target's key package bytes |
//! | 11 | `counter` | `u64`, per sender stay and target stay, from 0 |
//!
//! HPKE `info` = `"zaun/v1/voice-signal"` ‖ header; `aad` = field 10. The signature (ctx
//! `zaun/v1/voice-signal`) covers header ‖ `enc` ‖ `ct`.
//!
//! On the wire (`voice.signal` `data`, decoded): format ‖ suite ‖ counter (`u64`) ‖ `enc`
//! (1 120) ‖ `ct` (payload + 16-byte tag) ‖ signature ([`SIGNATURE_LEN`]). The receiver fills
//! fields 3–10 from the two verified key packages; it never reads them from the wire.
//!
//! The voice sessions here are the ones inside the key packages, not the host's
//! `voice_session` of the stay (the client maps one to the other when it adds a peer).

use std::fmt;

use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use zeroize::Zeroizing;

use super::identity::VoiceIdentity;
use super::package::SignedKeyPackage;
use super::{KEM_CIPHERTEXT_LEN, SUITE_V1, TAG_LEN, VoiceError};
use crate::crypto::rng::Predrawn;
use crate::crypto::{self, Context, SecretKey};
use crate::keys::{PublicKey, SIGNATURE_LEN, Signature};
use crate::signed::FORMAT_V1;

const SIGNAL_LABEL: &[u8] = b"zaun/v1/voice-signal";

/// The signed header of a sealed signal (see the module table): 186 bytes.
pub const SIGNAL_HEADER_LEN: usize = 1 + 1 + 32 + 16 + 16 + 16 + 32 + 16 + 16 + 32 + 8;
/// Bytes a sealed signal adds to its payload: format, suite, counter, X-Wing `enc`, AEAD tag
/// and composite signature, 4 520 bytes.
pub const SIGNAL_OVERHEAD: usize = 1 + 1 + 8 + KEM_CIPHERTEXT_LEN + TAG_LEN + SIGNATURE_LEN;
/// The largest payload one signal seals: an SDP with its candidates, as JSON.
pub const SIGNAL_PAYLOAD_MAX: usize = 8_192;
/// The largest sealed signal, 12 712 bytes: the `voice.signal` `data` limit.
pub const SIGNAL_WIRE_MAX: usize = SIGNAL_PAYLOAD_MAX + SIGNAL_OVERHEAD;

/// Offsets of the wire form.
const COUNTER_AT: usize = 2;
const ENC_AT: usize = COUNTER_AT + 8;
const CT_AT: usize = ENC_AT + KEM_CIPHERTEXT_LEN;

/// The two stays a signal goes between, from their verified key packages.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SignalRoute {
    /// Fields 1–10 of the header (the counter goes last).
    fixed: [u8; SIGNAL_HEADER_LEN - 8],
    target_package: [u8; 32],
}

impl SignalRoute {
    /// The route from `sender`'s stay to `target`'s, both packages of the same channel.
    ///
    /// # Errors
    /// [`VoiceError::Mismatch`] when the packages are for different communities or channels,
    /// or are the same stay.
    pub fn between(
        sender: &SignedKeyPackage,
        target: &SignedKeyPackage,
    ) -> Result<Self, VoiceError> {
        let (s, t) = (sender.package(), target.package());
        if s.community_id != t.community_id {
            return Err(VoiceError::Mismatch("community_id"));
        }
        if s.channel_id != t.channel_id {
            return Err(VoiceError::Mismatch("channel_id"));
        }
        if s.voice_session == t.voice_session {
            return Err(VoiceError::Mismatch("voice_session"));
        }
        let target_package = target.hash();
        let mut fixed = [0u8; SIGNAL_HEADER_LEN - 8];
        let parts: [&[u8]; 10] = [
            &[FORMAT_V1],
            &[SUITE_V1],
            s.community_id.as_bytes(),
            s.channel_id.as_bytes(),
            s.member_id.as_bytes(),
            s.voice_session.as_bytes(),
            &sender.hash(),
            t.member_id.as_bytes(),
            t.voice_session.as_bytes(),
            &target_package,
        ];
        let mut at = 0;
        for p in parts {
            fixed[at..at + p.len()].copy_from_slice(p);
            at += p.len();
        }
        Ok(Self {
            fixed,
            target_package,
        })
    }

    fn header(&self, counter: u64) -> [u8; SIGNAL_HEADER_LEN] {
        let mut out = [0u8; SIGNAL_HEADER_LEN];
        out[..self.fixed.len()].copy_from_slice(&self.fixed);
        out[self.fixed.len()..].copy_from_slice(&counter.to_be_bytes());
        out
    }

    fn info(header: &[u8; SIGNAL_HEADER_LEN]) -> Vec<u8> {
        let mut info = Vec::with_capacity(SIGNAL_LABEL.len() + SIGNAL_HEADER_LEN);
        info.extend_from_slice(SIGNAL_LABEL);
        info.extend_from_slice(header);
        info
    }

    /// Seals `payload` to the target's package and signs it with the sender's member key.
    ///
    /// # Errors
    /// [`VoiceError::Length`] above [`SIGNAL_PAYLOAD_MAX`] or for an empty payload;
    /// [`VoiceError::Rng`]; [`VoiceError::Signal`] if HPKE fails; [`VoiceError::Signed`] if
    /// signing fails.
    pub fn seal(
        &self,
        member_key: &SecretKey,
        target: &SignedKeyPackage,
        counter: u64,
        payload: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        if payload.is_empty() || payload.len() > SIGNAL_PAYLOAD_MAX {
            return Err(VoiceError::Length("signal"));
        }
        if target.hash() != self.target_package {
            return Err(VoiceError::Mismatch("target_package"));
        }
        let header = self.header(counter);
        let mut rng = Predrawn::new()?;
        let (enc, ct) = hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha256, XWing>(
            &OpModeS::Base,
            target.package().kem_public.key(),
            &Self::info(&header),
            payload,
            &self.target_package,
            &mut rng,
        )
        .map_err(|_| VoiceError::Signal)?;
        let mut out = Vec::with_capacity(SIGNAL_OVERHEAD + payload.len());
        out.extend_from_slice(&header[..2]);
        out.extend_from_slice(&counter.to_be_bytes());
        out.extend_from_slice(&enc.to_bytes());
        out.extend_from_slice(&ct);
        let sig = crypto::sign(
            member_key,
            Context::VoiceSignal,
            &signed_message(&header, &out[ENC_AT..]),
        )
        .map_err(|e| VoiceError::Signed(e.into()))?;
        out.extend_from_slice(sig.as_bytes());
        Ok(out)
    }

    /// Opens a signal sealed on this route, at the target, with the target's `identity` and
    /// `own` package: checks the format, suite and length, then the sender's signature under
    /// `sender_key` (the roster's member key, which verified the sender's package), and only
    /// then opens it. Replays are the caller's to refuse, by the returned counter.
    ///
    /// # Errors
    /// [`VoiceError::Length`], [`VoiceError::Decode`] (format), [`VoiceError::UnknownSuite`],
    /// [`VoiceError::Signed`], [`VoiceError::Mismatch`] or [`VoiceError::Signal`].
    pub fn open(
        &self,
        identity: &VoiceIdentity,
        own: &SignedKeyPackage,
        sender_key: &PublicKey,
        min_suite: u8,
        wire: &[u8],
    ) -> Result<OpenedSignal, VoiceError> {
        if wire.len() <= SIGNAL_OVERHEAD || wire.len() > SIGNAL_WIRE_MAX {
            return Err(VoiceError::Length("signal"));
        }
        if wire[0] != FORMAT_V1 {
            return Err(VoiceError::Decode(
                crate::encoding::DecodeError::UnknownFormat(wire[0]),
            ));
        }
        if wire[1] != SUITE_V1 {
            return Err(VoiceError::UnknownSuite(wire[1]));
        }
        if own.hash() != self.target_package || own.package().kem_public != *identity.public_key() {
            return Err(VoiceError::Mismatch("target_package"));
        }
        let mut counter = [0u8; 8];
        counter.copy_from_slice(&wire[COUNTER_AT..ENC_AT]);
        let counter = u64::from_be_bytes(counter);
        let header = self.header(counter);
        let (sealed, sig) = wire.split_at(wire.len() - SIGNATURE_LEN);
        let sig = Signature::from_bytes(sig).map_err(|e| VoiceError::Signed(e.into()))?;
        crypto::verify(
            sender_key,
            &sig,
            Context::VoiceSignal,
            &signed_message(&header, &sealed[ENC_AT..]),
            min_suite,
        )
        .map_err(|e| VoiceError::Signed(e.into()))?;
        let enc = <XWing as Kem>::EncappedKey::from_bytes(&sealed[ENC_AT..CT_AT])
            .map_err(|_| VoiceError::Signal)?;
        let payload = Zeroizing::new(
            hpke::single_shot_open::<AesGcm256, HkdfSha256, XWing>(
                &OpModeR::Base,
                identity.secret(),
                &enc,
                &Self::info(&header),
                &sealed[CT_AT..],
                &self.target_package,
            )
            .map_err(|_| VoiceError::Signal)?,
        );
        Ok(OpenedSignal { counter, payload })
    }
}

impl fmt::Debug for SignalRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalRoute").finish_non_exhaustive()
    }
}

/// header ‖ `enc` ‖ `ct`: what the sender signs.
fn signed_message(header: &[u8; SIGNAL_HEADER_LEN], enc_ct: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(SIGNAL_HEADER_LEN + enc_ct.len());
    m.extend_from_slice(header);
    m.extend_from_slice(enc_ct);
    m
}

/// A signal that verified and opened.
pub struct OpenedSignal {
    /// The sender's counter for this route.
    pub counter: u64,
    /// What the sender said.
    pub payload: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for OpenedSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedSignal")
            .field("counter", &self.counter)
            .field("len", &self.payload.len())
            .finish()
    }
}
