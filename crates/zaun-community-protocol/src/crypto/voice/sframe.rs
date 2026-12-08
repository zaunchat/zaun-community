//! SFrame (RFC 9605) with cipher suite `AES_256_GCM_SHA512_128` (`0x0005`): Nh 64, Nk 32,
//! Nn 12, Nt 16. The header is the AEAD's associated data together with caller metadata.
//!
//! KIDs are `tag ‖ epoch`: a 24-bit tag from the sender's voice session ([`kid_for`]) above a
//! 32-bit epoch, so every (sender session, epoch) has its own key and counters restart safely
//! at zero with each new base key.

use std::fmt;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use sha2::Sha512;
use sha3::{Digest, Sha3_256};
use zeroize::Zeroizing;

use super::session::VoiceSessionId;
use super::{SenderKey, TAG_LEN, VoiceError};

/// The SFrame cipher suite: `AES_256_GCM_SHA512_128`.
pub const SFRAME_CIPHER_SUITE: u16 = 0x0005;
const NK: usize = 32;
const NN: usize = 12;
/// Longest header: config byte, 8-byte KID, 8-byte CTR.
pub const HEADER_MAX: usize = 17;
/// Most bytes SFrame adds to a frame: the longest header and the tag.
pub const SFRAME_OVERHEAD_MAX: usize = HEADER_MAX + TAG_LEN;
/// Frames one base key may seal before the sender must rekey (2^32: far beyond a session's
/// length at 50 frames a second, and well inside AES-GCM's limits for distinct nonces).
pub const FRAMES_PER_KEY: u64 = 1 << 32;
/// Counters a receiver accepts behind the highest one seen (out-of-order delivery) on a
/// signalling route.
pub const REPLAY_WINDOW: u64 = 128;
/// Counters a receiver accepts behind the highest one seen for a sender's frames. A sender
/// seals every frame, audio and video, for every peer under one counter, and a large video
/// frame reaches the receiver's transform only once all its packets did (paced, perhaps
/// retransmitted), while the audio sealed after it has already arrived: in a mesh of 8 at
/// about 600 seals a second, 1 024 counters is over 1.5 s of reordering.
pub const FRAME_REPLAY_WINDOW: u64 = 1024;

const KID_LABEL: &[u8] = b"zaun/v1/voice-kid";

/// The KID of a sender's epoch: the first 3 bytes of `SHA3-256("zaun/v1/voice-kid" ‖ session)`
/// above the 32-bit epoch.
#[must_use]
pub fn kid_for(session: &VoiceSessionId, epoch: u32) -> u64 {
    (session_tag(session) << 32) | u64::from(epoch)
}

pub(super) fn session_tag(session: &VoiceSessionId) -> u64 {
    let mut h = Sha3_256::new();
    h.update(KID_LABEL);
    h.update(session.as_bytes());
    let d = h.finalize();
    u64::from_be_bytes([0, 0, 0, 0, 0, d[0], d[1], d[2]])
}

/// An SFrame header (RFC 9605 §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// The key id.
    pub kid: u64,
    /// The counter.
    pub ctr: u64,
}

fn compact(v: u64) -> ([u8; 8], usize) {
    let bytes = v.to_be_bytes();
    let len = 8 - (v.leading_zeros() / 8) as usize;
    (bytes, len.max(1))
}

impl Header {
    /// Appends the minimal encoding.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        let mut config = 0u8;
        let mut tail = [0u8; 16];
        let mut n = 0;
        for (value, shift) in [(self.kid, 4u8), (self.ctr, 0u8)] {
            if value < 8 {
                #[allow(clippy::cast_possible_truncation, reason = "value < 8")]
                let bits = value as u8;
                config |= bits << shift;
            } else {
                let (bytes, len) = compact(value);
                #[allow(clippy::cast_possible_truncation, reason = "len is 1..=8")]
                let field = 0b1000 | (len as u8 - 1);
                config |= field << shift;
                tail[n..n + len].copy_from_slice(&bytes[8 - len..]);
                n += len;
            }
        }
        out.push(config);
        out.extend_from_slice(&tail[..n]);
    }

    /// The minimal encoding.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_MAX);
        self.encode_into(&mut out);
        out
    }

    /// Parses the header at the start of `frame`; returns it and its length. Non-minimal
    /// encodings are rejected, so each header has exactly one encoding.
    ///
    /// # Errors
    /// [`VoiceError::Header`].
    pub fn parse(frame: &[u8]) -> Result<(Self, usize), VoiceError> {
        let config = *frame.first().ok_or(VoiceError::Header)?;
        let mut pos = 1;
        let mut field = |nibble: u8| -> Result<u64, VoiceError> {
            if nibble & 0b1000 == 0 {
                return Ok(u64::from(nibble));
            }
            let len = usize::from(nibble & 0b111) + 1;
            let bytes = frame.get(pos..pos + len).ok_or(VoiceError::Header)?;
            pos += len;
            let mut be = [0u8; 8];
            be[8 - len..].copy_from_slice(bytes);
            let v = u64::from_be_bytes(be);
            if v < 8 || compact(v).1 != len {
                return Err(VoiceError::Header);
            }
            Ok(v)
        };
        let kid = field(config >> 4)?;
        let ctr = field(config & 0x0f)?;
        Ok((Self { kid, ctr }, pos))
    }
}

/// RFC 9605 §4.4.2 `derive_key_salt` for suite `0x0005`.
#[must_use]
pub fn derive_key_salt(kid: u64, base_key: &[u8]) -> (Zeroizing<[u8; NK]>, [u8; NN]) {
    let hk = Hkdf::<Sha512>::new(Some(&[]), base_key);
    let mut key = Zeroizing::new([0u8; NK]);
    let mut salt = [0u8; NN];
    let label = |what: &[u8]| {
        let mut l = Vec::with_capacity(32);
        l.extend_from_slice(b"SFrame 1.0 Secret ");
        l.extend_from_slice(what);
        l.extend_from_slice(&kid.to_be_bytes());
        l.extend_from_slice(&SFRAME_CIPHER_SUITE.to_be_bytes());
        l
    };
    // Nk and Nn are far below 255 × Nh, so expansion cannot fail.
    let _ = hk.expand(&label(b"key "), key.as_mut());
    let _ = hk.expand(&label(b"salt "), &mut salt);
    (key, salt)
}

struct FrameKey {
    kid: u64,
    cipher: Aes256Gcm,
    salt: [u8; NN],
}

impl FrameKey {
    #[allow(
        clippy::expect_used,
        reason = "the derived key is exactly Nk = 32 bytes"
    )]
    fn new(base: &[u8], kid: u64) -> Self {
        let (key, salt) = derive_key_salt(kid, base);
        let cipher = Aes256Gcm::new_from_slice(key.as_ref()).expect("a 32-byte key");
        Self { kid, cipher, salt }
    }

    fn nonce(&self, ctr: u64) -> [u8; NN] {
        let mut nonce = self.salt;
        for (n, c) in nonce[NN - 8..].iter_mut().zip(ctr.to_be_bytes()) {
            *n ^= c;
        }
        nonce
    }

    fn seal(&self, ctr: u64, metadata: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, VoiceError> {
        let mut out = Header { kid: self.kid, ctr }.to_bytes();
        let mut aad = Vec::with_capacity(out.len() + metadata.len());
        aad.extend_from_slice(&out);
        aad.extend_from_slice(metadata);
        let ct = self
            .cipher
            .encrypt(
                &Nonce::from(self.nonce(ctr)),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| VoiceError::Open)?;
        out.extend_from_slice(&ct);
        Ok(out)
    }

    fn open(
        &self,
        header: Header,
        header_len: usize,
        metadata: &[u8],
        frame: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        let (head, ct) = frame.split_at(header_len);
        let mut aad = Vec::with_capacity(head.len() + metadata.len());
        aad.extend_from_slice(head);
        aad.extend_from_slice(metadata);
        self.cipher
            .decrypt(
                &Nonce::from(self.nonce(header.ctr)),
                Payload { msg: ct, aad: &aad },
            )
            .map_err(|_| VoiceError::Open)
    }
}

/// Seals this participant's frames under one base key and KID. The counter starts at zero and
/// never repeats; after [`FRAMES_PER_KEY`] frames it refuses and the sender rekeys.
pub struct FrameSealer {
    key: FrameKey,
    ctr: u64,
}

impl FrameSealer {
    /// A sealer for `base` under `kid`. A base key is used by one sender only.
    #[must_use]
    pub fn new(base: &SenderKey, kid: u64) -> Self {
        Self {
            key: FrameKey::new(base.expose(), kid),
            ctr: 0,
        }
    }

    /// A sealer over a raw base key of any length (the RFC 9605 vectors use 16 bytes).
    #[cfg(test)]
    pub(super) fn from_raw(base: &[u8], kid: u64) -> Self {
        Self {
            key: FrameKey::new(base, kid),
            ctr: 0,
        }
    }

    /// The KID frames are sealed under.
    #[must_use]
    pub const fn kid(&self) -> u64 {
        self.key.kid
    }

    /// `header ‖ AES-256-GCM(frame)`, authenticating the header and `metadata`.
    ///
    /// # Errors
    /// [`VoiceError::Exhausted`] after [`FRAMES_PER_KEY`] frames.
    pub fn seal(&mut self, metadata: &[u8], frame: &[u8]) -> Result<Vec<u8>, VoiceError> {
        if self.ctr >= FRAMES_PER_KEY {
            return Err(VoiceError::Exhausted);
        }
        let out = self.key.seal(self.ctr, metadata, frame)?;
        self.ctr += 1;
        Ok(out)
    }

    #[cfg(test)]
    pub(super) fn seal_at(
        &self,
        ctr: u64,
        metadata: &[u8],
        frame: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        self.key.seal(ctr, metadata, frame)
    }
}

impl fmt::Debug for FrameSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameSealer")
            .field("kid", &self.key.kid)
            .field("ctr", &self.ctr)
            .finish_non_exhaustive()
    }
}

/// Counters seen behind the highest one (RFC 9605 §9.3 leaves replay protection to us):
/// `64 × WORDS` of them, as a ring of bits indexed by counter.
#[derive(Debug, Clone, Copy)]
pub(super) struct Window<const WORDS: usize> {
    highest: Option<u64>,
    seen: [u64; WORDS],
}

/// A signalling route's window: [`REPLAY_WINDOW`] counters.
pub(super) type ReplayWindow = Window<2>;
/// A sender's frames' window: [`FRAME_REPLAY_WINDOW`] counters.
pub(super) type FrameWindow = Window<16>;

impl<const WORDS: usize> Default for Window<WORDS> {
    fn default() -> Self {
        Self {
            highest: None,
            seen: [0; WORDS],
        }
    }
}

impl<const WORDS: usize> Window<WORDS> {
    #[allow(clippy::cast_possible_truncation, reason = "WORDS is a small constant")]
    const BITS: u64 = WORDS as u64 * 64;

    #[allow(
        clippy::cast_possible_truncation,
        reason = "the index is below WORDS * 64"
    )]
    const fn slot(ctr: u64) -> (usize, u64) {
        let bit = ctr % Self::BITS;
        ((bit / 64) as usize, 1u64 << (bit % 64))
    }

    fn get(&self, ctr: u64) -> bool {
        let (word, mask) = Self::slot(ctr);
        self.seen[word] & mask != 0
    }

    fn set(&mut self, ctr: u64, on: bool) {
        let (word, mask) = Self::slot(ctr);
        if on {
            self.seen[word] |= mask;
        } else {
            self.seen[word] &= !mask;
        }
    }

    pub(super) fn check(&self, ctr: u64) -> Result<(), VoiceError> {
        let Some(top) = self.highest else {
            return Ok(());
        };
        if ctr > top {
            return Ok(());
        }
        if top - ctr >= Self::BITS || self.get(ctr) {
            return Err(VoiceError::Replay);
        }
        Ok(())
    }

    pub(super) fn mark(&mut self, ctr: u64) {
        match self.highest {
            Some(top) if ctr <= top => self.set(ctr, true),
            Some(top) => {
                // The counters the window moves past are forgotten as it moves.
                if ctr - top >= Self::BITS {
                    self.seen = [0; WORDS];
                } else {
                    for c in top + 1..ctr {
                        self.set(c, false);
                    }
                }
                self.set(ctr, true);
                self.highest = Some(ctr);
            }
            None => {
                self.set(ctr, true);
                self.highest = Some(ctr);
            }
        }
    }
}

/// Opens one sender's frames for one KID, rejecting replays.
pub struct FrameOpener {
    key: FrameKey,
    window: FrameWindow,
}

impl FrameOpener {
    /// An opener for `base` under `kid` (decryption only).
    #[must_use]
    pub fn new(base: &SenderKey, kid: u64) -> Self {
        Self {
            key: FrameKey::new(base.expose(), kid),
            window: FrameWindow::default(),
        }
    }

    /// An opener over a raw base key of any length (the RFC 9605 vectors use 16 bytes).
    #[cfg(test)]
    pub(super) fn from_raw(base: &[u8], kid: u64) -> Self {
        Self {
            key: FrameKey::new(base, kid),
            window: FrameWindow::default(),
        }
    }

    /// The KID this opener accepts.
    #[must_use]
    pub const fn kid(&self) -> u64 {
        self.key.kid
    }

    /// Opens a sealed frame. The counter is recorded only once the frame authenticates.
    ///
    /// # Errors
    /// [`VoiceError::Header`], [`VoiceError::UnknownKid`] for another KID,
    /// [`VoiceError::Replay`] or [`VoiceError::Open`].
    pub fn open(&mut self, metadata: &[u8], frame: &[u8]) -> Result<Vec<u8>, VoiceError> {
        let (header, len) = Header::parse(frame)?;
        self.open_parsed(header, len, metadata, frame)
    }

    pub(super) fn open_parsed(
        &mut self,
        header: Header,
        header_len: usize,
        metadata: &[u8],
        frame: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        if header.kid != self.key.kid {
            return Err(VoiceError::UnknownKid);
        }
        self.window.check(header.ctr)?;
        let plain = self.key.open(header, header_len, metadata, frame)?;
        self.window.mark(header.ctr);
        Ok(plain)
    }
}

impl fmt::Debug for FrameOpener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameOpener")
            .field("kid", &self.key.kid)
            .finish_non_exhaustive()
    }
}
