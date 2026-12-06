//! Helpers for a community owner, the holder of the root key (§4, ADR-0005, ADR-0011): the
//! genesis descriptor and host delegation, `community.create`, root rotation and recovery
//! with the pre-committed recovery key, descriptor revisions and export approvals. The root
//! and recovery keys never leave the owner's devices; only signed objects do.

mod approve;
mod content;
mod create;
mod genesis;
mod revise;
mod rotate;

pub use approve::approve_export;
pub use content::DescriptorContent;
pub use create::create_body;
pub use genesis::{Genesis, delegate, genesis};
pub use revise::{next_revision, publish_body, resign_delegation};
pub use rotate::{Rotated, rotate_root, rotated_revision};

use super::BuildError;
use crate::crypto::{self, SecretKey};
use crate::ids::{HostId, RngError};
use crate::keys::PublicKey;

/// Generates a fresh root key (§3.2): the community's identity. Store it sealed.
///
/// # Errors
/// [`RngError`] when the OS CSPRNG fails.
pub fn generate_root_key() -> Result<SecretKey, RngError> {
    SecretKey::generate()
}

/// Generates a fresh recovery key: the next root key, committed to by
/// `next_root_hash` (§4.6) and, at genesis, by the community id. Export it to offline
/// storage and keep it apart from the root key: rotating with it is the only way to replace
/// a lost or stolen root key.
///
/// # Errors
/// [`RngError`] when the OS CSPRNG fails.
pub fn generate_recovery_key() -> Result<SecretKey, RngError> {
    SecretKey::generate()
}

/// What an owner needs about a host to delegate to it (§4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// The host key.
    pub public_key: PublicKey,
    /// 1–4 SimpleX contact addresses of the host.
    pub addresses: Vec<String>,
}

impl HostInfo {
    /// Wraps a host key and addresses known to be authentic.
    #[must_use]
    pub const fn new(public_key: PublicKey, addresses: Vec<String>) -> Self {
        Self {
            public_key,
            addresses,
        }
    }

    /// From the host's advertised `HostId`, key and addresses: the key must derive the id.
    ///
    /// # Errors
    /// [`BuildError::HostId`] when it does not.
    pub fn from_advertised(
        host_id: HostId,
        public_key: PublicKey,
        addresses: Vec<String>,
    ) -> Result<Self, BuildError> {
        if crypto::host_id(&public_key) == host_id {
            Ok(Self::new(public_key, addresses))
        } else {
            Err(BuildError::HostId)
        }
    }

    /// The host's id.
    #[must_use]
    pub fn host_id(&self) -> HostId {
        crypto::host_id(&self.public_key)
    }
}
