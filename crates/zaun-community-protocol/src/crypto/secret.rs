//! The composite private key (specification §3.2).

use std::fmt;
use std::sync::OnceLock;

use ml_dsa::{ExpandedSigningKey, MlDsa65, Seed};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::composite::assemble_public_key;
use crate::ids::{RngError, fill_random};
use crate::keys::PublicKey;

/// Length of [`SecretKey`]: `mldsaSeed` (32) ‖ `edSK` (32).
pub const SECRET_KEY_LEN: usize = 64;

/// A suite-1 composite private key: `mldsaSeed` (FIPS 204 ξ, 32 B) ‖ `edSK` (32 B).
///
/// Never on the wire. `Debug` is redacted and the bytes are zeroized on drop. Its component
/// keys are used only inside this composite (RFC 10073 §3.1).
///
/// The ML-DSA-65 expanded signing key is derived from the seed once, on first use, and kept
/// with the key (it is zeroized on drop too): deriving it is about a fifth of the cost of a
/// signature, and a host signs a session proof for every `session.hello`.
#[derive(Clone)]
pub struct SecretKey {
    bytes: [u8; SECRET_KEY_LEN],
    expanded: OnceLock<Box<ExpandedSigningKey<MlDsa65>>>,
}

impl Zeroize for SecretKey {
    fn zeroize(&mut self) {
        self.bytes.zeroize();
        // `ExpandedSigningKey` zeroizes itself when dropped.
        drop(self.expanded.take());
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for SecretKey {}

impl SecretKey {
    /// A fresh key from the OS CSPRNG.
    ///
    /// # Errors
    /// [`RngError`] when `getrandom` fails.
    pub fn generate() -> Result<Self, RngError> {
        let mut key = Self::from_bytes(&[0u8; SECRET_KEY_LEN]);
        fill_random(&mut key.bytes)?;
        Ok(key)
    }

    /// Wraps the 64-byte encoding. The caller zeroizes its own copy.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; SECRET_KEY_LEN]) -> Self {
        Self {
            bytes: *bytes,
            expanded: OnceLock::new(),
        }
    }

    /// The 64-byte encoding, for sealed storage only.
    #[must_use]
    pub const fn expose_secret(&self) -> &[u8; SECRET_KEY_LEN] {
        &self.bytes
    }

    /// The ML-DSA-65 expanded signing key, derived from `mldsaSeed` on first use (zeroized
    /// on drop).
    pub(super) fn mldsa(&self) -> &ExpandedSigningKey<MlDsa65> {
        self.expanded.get_or_init(|| {
            let mut seed = Zeroizing::new([0u8; 32]);
            seed.copy_from_slice(&self.bytes[..32]);
            let seed = Zeroizing::new(Seed::from(*seed));
            Box::new(ExpandedSigningKey::from_seed(&seed))
        })
    }

    /// The Ed25519 signing key (zeroized on drop).
    pub(super) fn ed25519(&self) -> ed25519_dalek::SigningKey {
        let mut sk = Zeroizing::new([0u8; 32]);
        sk.copy_from_slice(&self.bytes[32..]);
        ed25519_dalek::SigningKey::from_bytes(&sk)
    }

    /// The composite public key (§3.4): suite `0x01` ‖ `mldsaPK` ‖ `edPK`.
    #[must_use]
    pub fn public_key(&self) -> PublicKey {
        let mldsa = self.mldsa().verifying_key().encode();
        let ed = self.ed25519().verifying_key().to_bytes();
        assemble_public_key(&mldsa, &ed)
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(<redacted>)")
    }
}
