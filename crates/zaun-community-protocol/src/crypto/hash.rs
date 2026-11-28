//! Identifier derivations and content hashes (specification §2, §3.2).

use sha3::{Digest, Sha3_256};

use crate::ids::{CommunityId, HostId};
use crate::keys::PublicKey;

const COMMUNITY_DOMAIN: &[u8] = b"zaun/community-id/v1";
const HOST_DOMAIN: &[u8] = b"zaun/host-id/v1";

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

/// `SHA3-256(bytes)`: how signed objects are identified, deduplicated and chained (never by
/// signature bytes, §3.2), for example a `delegation_hash`.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> [u8; 32] {
    Sha3_256::digest(bytes).into()
}
