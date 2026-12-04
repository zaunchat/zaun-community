//! Identifier derivations and content hashes (specification §2, §3.2).

use sha3::{Digest, Sha3_256};

use crate::ids::{CommunityId, HostId, PublisherId};
use crate::keys::PublicKey;

const COMMUNITY_DOMAIN: &[u8] = b"zaun/community-id/v1";
const HOST_DOMAIN: &[u8] = b"zaun/host-id/v1";
const PUBLISHER_DOMAIN: &[u8] = b"zaun/publisher-id/v1";

fn domain_hash(domain: &[u8], key: &PublicKey) -> [u8; 32] {
    let mut hasher = Sha3_256::new();
    hasher.update(domain);
    hasher.update([0x00]);
    hasher.update(key.as_bytes());
    hasher.finalize().into()
}

/// `CommunityId = SHA3-256("zaun/community-id/v1" ‖ 0x00 ‖ genesis root key)`, over the
/// 1 985-byte encoding including the suite byte. Always the **genesis** key (§4.6).
#[must_use]
pub fn community_id(genesis_root: &PublicKey) -> CommunityId {
    CommunityId::from_bytes(domain_hash(COMMUNITY_DOMAIN, genesis_root))
}

/// `HostId = SHA3-256("zaun/host-id/v1" ‖ 0x00 ‖ host public key)`.
#[must_use]
pub fn host_id(host_public_key: &PublicKey) -> HostId {
    HostId::from_bytes(domain_hash(HOST_DOMAIN, host_public_key))
}

/// `PublisherId = SHA3-256("zaun/publisher-id/v1" ‖ 0x00 ‖ publisher key)` (§4.9).
#[must_use]
pub fn publisher_id(publisher_key: &PublicKey) -> PublisherId {
    PublisherId::from_bytes(domain_hash(PUBLISHER_DOMAIN, publisher_key))
}

/// `SHA3-256(bytes)`: how signed objects are identified, deduplicated and chained (never by
/// signature bytes, §3.2), for example a `delegation_hash`.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> [u8; 32] {
    Sha3_256::digest(bytes).into()
}

/// An incremental [`content_hash`], for attachment files read in pieces (§8.5).
#[derive(Clone, Default)]
pub struct Sha3Hasher(Sha3_256);

impl std::fmt::Debug for Sha3Hasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sha3Hasher")
    }
}

impl Sha3Hasher {
    /// An empty hash.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds `bytes`.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The digest.
    #[must_use]
    pub fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}
