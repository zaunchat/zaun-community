//! Rotation-chain verification (specification §4.6).

use super::{ChainHead, RootRotation, SignedRootRotation};
use crate::crypto;
use crate::encoding::{DecodeError, Reader};
use crate::ids::CommunityId;
use crate::keys::{PUBLIC_KEY_LEN, PublicKey};
use crate::signed::error::{RotationError, SignedError};
use crate::signed::object::{Signed, read_format};

/// Bytes before the first key in both `RootRotation` (`format`, `community_id`,
/// `rotation_seq`) and `CommunityDescriptor` (`format`, `community_id`, `revision`).
const KEY_OFFSET: usize = 32 + 8;

/// The **claimed** genesis key and genesis commitment: the key is the first rotation's
/// `old_root`, or the descriptor's `root_public_key` when the chain is empty (both at byte
/// offset 41); the commitment is the descriptor's `genesis_next_hash` (byte offset 2 026,
/// right after `root_public_key`, §4.1).
///
/// Both are read from unverified bytes at fixed offsets. They are authenticated only by
/// [`verify_chain`], which checks that together they derive the expected community id, and
/// then by the signatures and commitments they verify.
///
/// # Errors
/// [`DecodeError`] when the bytes are too short or the key has an unknown suite.
pub fn claimed_genesis(
    descriptor_bytes: &[u8],
    chain: &[SignedRootRotation],
) -> Result<(PublicKey, [u8; 32]), DecodeError> {
    // SPEC: §3.6 says to verify before decoding, but the genesis key and commitment needed
    // for that are inside the bytes. Reading them at fixed offsets and binding them by the
    // community-id hash before any signature check is the narrowest reading that can work.
    let mut r = Reader::new(descriptor_bytes);
    read_format(&mut r)?;
    r.fixed(KEY_OFFSET + PUBLIC_KEY_LEN)?;
    let genesis_next_hash: [u8; 32] = r.get()?;
    let bytes = chain
        .first()
        .map_or(descriptor_bytes, |first| first.bytes.as_slice());
    let mut r = Reader::new(bytes);
    read_format(&mut r)?;
    r.fixed(KEY_OFFSET)?;
    Ok((r.get()?, genesis_next_hash))
}

/// Verifies a rotation chain from the genesis key (§4.6).
///
/// `genesis` and `genesis_next_hash` must derive `community_id`, and the genesis key must not
/// commit to itself. For rotation `i` (1-based, list order) the claimed `new_root` (read at
/// its fixed offset) must hash to the commitment in force (`next_root_hash`), its signature
/// is verified under that key **before** decoding, and then `community_id`,
/// `rotation_seq = i`, `old_root = Kᵢ₋₁`, a non-decreasing suite and a never-repeated key are
/// checked. The rotation's own `next_root_hash` becomes the commitment in force.
///
/// # Errors
/// [`RotationError`] naming the first failing rotation.
pub fn verify_chain(
    community_id: &CommunityId,
    genesis: &PublicKey,
    genesis_next_hash: &[u8; 32],
    chain: &[SignedRootRotation],
) -> Result<ChainHead, RotationError> {
    if crypto::community_id(genesis, genesis_next_hash) != *community_id
        || crypto::next_root_hash(genesis) == *genesis_next_hash
    {
        return Err(RotationError::Genesis);
    }
    let mut head = ChainHead::genesis_only(genesis.clone(), *genesis_next_hash);
    for (position, link) in chain.iter().enumerate() {
        let index = u64::try_from(position + 1).map_err(|_| RotationError::TooLong)?;
        let signed = |error| RotationError::Signed { index, error };
        let new_root = link
            .claimed_new_root()
            .map_err(|e| signed(SignedError::Decode(e)))?;
        // Pre-rotation: only the key the previous commitment named may rotate.
        if crypto::next_root_hash(&new_root) != *head.next_root_hash() {
            return Err(RotationError::Commitment(index));
        }
        // SPEC: §3.3 applies a community's `min_suite` to its signatures, but a historical
        // rotation signed by a retired lower-suite key must stay verifiable after a suite
        // upgrade. A rotation's signature therefore uses the suite of the key that made it;
        // the suite never decreasing along the chain is the downgrade protection.
        let suite = new_root.suite().byte();
        let rotation =
            Signed::<RootRotation>::verify_and_decode(&link.bytes, &link.sig, &new_root, suite)
                .map_err(signed)?
                .into_object();
        if rotation.community_id != *community_id {
            return Err(RotationError::Community(index));
        }
        if rotation.rotation_seq != index {
            return Err(RotationError::Sequence(index));
        }
        if rotation.old_root != *head.key() {
            return Err(RotationError::OldRoot(index));
        }
        if suite < head.suite() {
            return Err(RotationError::SuiteDowngrade(index));
        }
        // SPEC: §4.6 does not forbid a rotation back to a key the chain already had. A
        // retired key may be exposed (the reason to rotate), so bringing it back is refused.
        if head.contains(&rotation.new_root) {
            return Err(RotationError::RepeatedKey(index));
        }
        head.push(link.clone(), rotation.new_root, rotation.next_root_hash);
    }
    Ok(head)
}
