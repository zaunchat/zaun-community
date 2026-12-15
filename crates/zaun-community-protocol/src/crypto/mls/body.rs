//! What members seal in an encrypted channel (ADR-0023): the plaintext of an MLS application
//! message, and the encryption of the files it refers to.
//!
//! A [`SealedBody`] is JSON, versioned by `v`. Files are encrypted by the uploader before they
//! leave the client ([`seal_file`]): the host and the file servers hold only ciphertext, and
//! each file's key travels in the sealed body of the message that posts it.

use std::fmt;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::command::object::{Embed, Opaque};
use crate::ids::{AttachmentId, fill_random};

/// The sealed body version this crate writes and reads.
pub const SEALED_BODY_V1: u8 = 1;

/// The plaintext of a message in an encrypted channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedBody {
    /// [`SEALED_BODY_V1`].
    pub v: u8,
    /// The message text (≤ 4 000 scalars, as `message.send`).
    #[serde(default)]
    pub content: String,
    /// Embeds, as `message.send`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// The keys and real names of the message's attachments, which the host knows only as
    /// ciphertext.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SealedFile>,
}

/// One attachment of a sealed message.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedFile {
    /// The attachment (one of the message's `attachments`).
    pub attachment_id: AttachmentId,
    /// The file key, 32 bytes.
    pub key: Opaque,
    /// The real file name.
    pub filename: String,
    /// The real media type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// The plaintext size in bytes.
    pub size: u64,
}

impl fmt::Debug for SealedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SealedFile")
            .field("attachment_id", &self.attachment_id)
            .field("key", &"<redacted>")
            .field("filename", &self.filename)
            .field("content_type", &self.content_type)
            .field("size", &self.size)
            .finish()
    }
}

/// A sealed body that does not decode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SealedBodyError {
    /// Not JSON of this shape.
    #[error("malformed sealed body")]
    Malformed,
    /// A version this crate does not read.
    #[error("unsupported sealed body version {0}")]
    Version(u8),
}

impl SealedBody {
    /// A text message.
    #[must_use]
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            v: SEALED_BODY_V1,
            content: content.into(),
            embeds: Vec::new(),
            files: Vec::new(),
        }
    }

    /// The bytes to seal.
    #[must_use]
    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        // A struct of strings, ids and byte vectors always serialises.
        Zeroizing::new(serde_json::to_vec(self).unwrap_or_default())
    }

    /// Reads opened bytes.
    ///
    /// # Errors
    /// [`SealedBodyError`] when the bytes are not a sealed body of a known version.
    pub fn decode(bytes: &[u8]) -> Result<Self, SealedBodyError> {
        let body: Self = serde_json::from_slice(bytes).map_err(|_| SealedBodyError::Malformed)?;
        if body.v != SEALED_BODY_V1 {
            return Err(SealedBodyError::Version(body.v));
        }
        Ok(body)
    }
}

/// A file key's length.
pub const FILE_KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// A file that fails to seal or open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileSealError {
    /// The OS CSPRNG failed.
    #[error("no randomness")]
    Rng,
    /// Wrong key, or the ciphertext was altered.
    #[error("the file does not open")]
    Open,
}

/// Encrypts a file for upload: a fresh 32-byte key, and `nonce ‖ AES-256-GCM(file)`. The key
/// is used for this one file only.
///
/// # Errors
/// [`FileSealError::Rng`] when the CSPRNG fails.
pub fn seal_file(plain: &[u8]) -> Result<(Zeroizing<[u8; FILE_KEY_LEN]>, Vec<u8>), FileSealError> {
    let mut key = Zeroizing::new([0u8; FILE_KEY_LEN]);
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(key.as_mut()).map_err(|_| FileSealError::Rng)?;
    fill_random(&mut nonce).map_err(|_| FileSealError::Rng)?;
    let cipher = Aes256Gcm::new(&(*key).into());
    let ct = cipher
        .encrypt(&Nonce::from(nonce), plain)
        .map_err(|_| FileSealError::Rng)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok((key, out))
}

/// Opens a file sealed by [`seal_file`].
///
/// # Errors
/// [`FileSealError::Open`] for a wrong key or altered bytes.
pub fn open_file(key: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, FileSealError> {
    let key: [u8; FILE_KEY_LEN] = key.try_into().map_err(|_| FileSealError::Open)?;
    let key = Zeroizing::new(key);
    if sealed.len() < NONCE_LEN {
        return Err(FileSealError::Open);
    }
    let (nonce, ct) = sealed.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| FileSealError::Open)?;
    let cipher = Aes256Gcm::new(&(*key).into());
    cipher
        .decrypt(&Nonce::from(nonce), ct)
        .map(Zeroizing::new)
        .map_err(|_| FileSealError::Open)
}
