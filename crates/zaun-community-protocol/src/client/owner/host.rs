//! [`HostInfo`]: the host a community delegates to.

use crate::client::BuildError;
use crate::crypto;
use crate::ids::HostId;
use crate::keys::PublicKey;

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
