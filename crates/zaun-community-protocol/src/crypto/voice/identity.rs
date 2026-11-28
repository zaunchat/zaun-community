//! A participant's X-Wing key pair, made fresh for each voice session.

use std::fmt;

use hpke::kem::XWing;
use hpke::{Deserializable, Kem, Serializable};
use zeroize::Zeroizing;

use super::{KEM_PUBLIC_LEN, VoiceError};
use crate::ids::fill_random;

pub(super) type XWingSecret = <XWing as Kem>::PrivateKey;
pub(super) type XWingPublic = <XWing as Kem>::PublicKey;

/// An X-Wing encapsulation key (ML-KEM-768 ‖ X25519, 1 216 bytes), validated on parse.
#[derive(Clone, PartialEq, Eq)]
pub struct VoicePublicKey {
    bytes: [u8; KEM_PUBLIC_LEN],
    key: XWingPublic,
}

impl VoicePublicKey {
    /// Parses and validates the encoding (the ML-KEM-768 part must be canonical).
    ///
    /// # Errors
    /// [`VoiceError::PublicKey`] for an invalid key, [`VoiceError::Length`] for a wrong length.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VoiceError> {
        let arr: [u8; KEM_PUBLIC_LEN] = bytes
            .try_into()
            .map_err(|_| VoiceError::Length("voice public key"))?;
        let key = XWingPublic::from_bytes(&arr).map_err(|_| VoiceError::PublicKey)?;
        Ok(Self { bytes: arr, key })
    }

    /// The 1 216-byte encoding.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; KEM_PUBLIC_LEN] {
        &self.bytes
    }

    pub(super) const fn key(&self) -> &XWingPublic {
        &self.key
    }
}

impl fmt::Debug for VoicePublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = crate::crypto::content_hash(&self.bytes);
        write!(f, "VoicePublicKey(sha3:{})", crate::b64::encode(&h[..8]))
    }
}

/// A voice session's X-Wing key pair. The secret is the 32-byte X-Wing seed, zeroized on drop
/// and never printed. It lives only as long as the voice session; it is never stored.
pub struct VoiceIdentity {
    secret: XWingSecret,
    public: VoicePublicKey,
}

impl VoiceIdentity {
    /// A fresh key pair from the OS CSPRNG.
    ///
    /// # Errors
    /// [`VoiceError::Rng`] when the CSPRNG fails.
    pub fn generate() -> Result<Self, VoiceError> {
        let mut seed = Zeroizing::new([0u8; 32]);
        fill_random(seed.as_mut())?;
        Self::from_seed(&seed)
    }

    /// The key pair of an X-Wing seed (the X-Wing decapsulation key, draft §5.2). Tests and
    /// known-answer vectors only; real sessions use [`Self::generate`].
    ///
    /// # Errors
    /// [`VoiceError::PublicKey`] if the derived public key does not re-parse (never expected).
    pub fn from_seed(seed: &[u8; 32]) -> Result<Self, VoiceError> {
        let secret = XWingSecret::from_bytes(seed).map_err(|_| VoiceError::PublicKey)?;
        let public = XWing::sk_to_pk(&secret);
        let public = VoicePublicKey::from_bytes(&public.to_bytes())?;
        Ok(Self { secret, public })
    }

    /// The public half, published in the key package.
    #[must_use]
    pub const fn public_key(&self) -> &VoicePublicKey {
        &self.public
    }

    pub(super) const fn secret(&self) -> &XWingSecret {
        &self.secret
    }
}

impl fmt::Debug for VoiceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceIdentity")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}
