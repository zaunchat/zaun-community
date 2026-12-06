//! The host's two secrets: the signing key (`host.key`) and the symmetric host secret
//! (`secret.key`). The secret keys what the host derives for itself alone: invitation
//! secrets (§8.6) and the sealing key of secrets at rest (`db::secrets`). Kept apart from the
//! signing key, so a signing key that has to move (a hardware token, a key file on another
//! volume) does not take them along, and so they never depend on signature material.

use std::fmt;

use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{RngError, fill_random};
use zeroize::Zeroizing;

/// Length of the host secret, bytes.
pub const HOST_SECRET_LEN: usize = 32;

/// The host secret (`secret.key`): 32 random bytes. `Debug` is redacted; zeroized on drop.
#[derive(Clone)]
pub struct HostSecret(Zeroizing<[u8; HOST_SECRET_LEN]>);

impl HostSecret {
    /// 32 fresh random bytes.
    ///
    /// # Errors
    /// [`RngError`] when the OS random source fails.
    pub fn generate() -> Result<Self, RngError> {
        let mut bytes = Zeroizing::new([0u8; HOST_SECRET_LEN]);
        fill_random(bytes.as_mut_slice())?;
        Ok(Self(bytes))
    }

    /// The secret from its bytes (a loaded `secret.key`).
    #[must_use]
    pub fn from_bytes(bytes: &[u8; HOST_SECRET_LEN]) -> Self {
        Self(Zeroizing::new(*bytes))
    }

    /// The bytes, to write `secret.key` or derive a key.
    #[must_use]
    pub fn expose_secret(&self) -> &[u8; HOST_SECRET_LEN] {
        &self.0
    }
}

impl fmt::Debug for HostSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostSecret(<redacted>)")
    }
}

/// What [`crate::Engine::open`] needs to act as this host.
#[derive(Debug, Clone)]
pub struct HostKeys {
    /// The signing key (`host.key`): the host id, session proofs, export manifests.
    pub host: SecretKey,
    /// The host secret (`secret.key`): invitation secrets and secrets at rest.
    pub secret: HostSecret,
}

impl HostKeys {
    /// Fresh keys (tests and a host's first start).
    ///
    /// # Errors
    /// [`RngError`] when the OS random source fails.
    pub fn generate() -> Result<Self, RngError> {
        Ok(Self {
            host: SecretKey::generate()?,
            secret: HostSecret::generate()?,
        })
    }
}
