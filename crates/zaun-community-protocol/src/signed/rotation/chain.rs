//! Rotation-chain verification (specification §4.6).

use super::{ChainHead, RootRotation, SignedRootRotation};
use crate::crypto::{self, Context};
use crate::encoding::{DecodeError, Reader};
use crate::ids::CommunityId;
use crate::keys::PublicKey;
use crate::signed::error::{RotationError, SignedError};
use crate::signed::object::{Signed, read_format};

/// Bytes before the first key in both `RootRotation` (`format`, `community_id`,
/// `rotation_seq`) and `CommunityDescriptor` (`format`, `community_id`, `revision`).
const KEY_OFFSET: usize = 32 + 8;

/// The **claimed** genesis key: the first rotation's `old_root`, or the descriptor's
/// `root_public_key` when the chain is empty (§4.6).
///
/// The key is read from unverified bytes at a fixed offset. It is authenticated only by
/// [`verify_chain`], which checks that it derives the expected community id, and then by the
/// signatures it verifies.
///
/// # Errors
/// [`DecodeError`] when the bytes are too short or the key has an unknown suite.
pub fn claimed_genesis(
    descriptor_bytes: &[u8],
    chain: &[SignedRootRotation],
) -> Result<PublicKey, DecodeError> {
    // SPEC: §3.6 says to verify before decoding, but the genesis key needed for that is
    // inside the bytes. Reading it at its fixed offset and binding it by the community-id
    // hash before any signature check is the narrowest reading that can work.
    let bytes = chain
        .first()
        .map_or(descriptor_bytes, |first| first.bytes.as_slice());
    let mut r = Reader::new(bytes);
    read_format(&mut r)?;
    r.fixed(KEY_OFFSET)?;
    r.get()
}

/// Verifies a rotation chain from the genesis key (§4.6): `genesis` must derive
/// `community_id`; for rotation `i` (1-based, list order) `sig_old` verifies under `Kᵢ₋₁`
/// **before** decoding, then `community_id`, `rotation_seq = i`, `old_root = Kᵢ₋₁`,
/// `new_suite ≥` the previous suite and `sig_new` under `new_root` are checked.
///
/// # Errors
/// [`RotationError`] naming the first failing rotation.
pub fn verify_chain(
    community_id: &CommunityId,
    genesis: &PublicKey,
    chain: &[SignedRootRotation],
) -> Result<ChainHead, RotationError> {
    if crypto::community_id(genesis) != *community_id {
        return Err(RotationError::Genesis);
    }
    let mut head = ChainHead::genesis_only(genesis.clone());
    for (position, link) in chain.iter().enumerate() {
        let index = u64::try_from(position + 1).map_err(|_| RotationError::TooLong)?;
        let signed = |error| RotationError::Signed { index, error };
        // SPEC: §3.3 applies a community's `min_suite` to its signatures, but a historical
        // rotation signed by a retired lower-suite key must stay verifiable after a suite
        // upgrade. Rotation signatures therefore use the suite of the key that made them;
        // `new_suite` never decreasing is the downgrade protection for the chain.
        let rotation = Signed::<RootRotation>::verify_and_decode(
            &link.bytes,
            &link.sig_old,
            head.key(),
            head.suite(),
        )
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
        if rotation.new_suite < head.suite() {
            return Err(RotationError::SuiteDowngrade(index));
        }
        // SPEC: §4.6 does not forbid a rotation back to a key the chain already had. A
        // retired key may be exposed (the reason to rotate), so bringing it back is refused.
        if head.contains(&rotation.new_root) {
            return Err(RotationError::RepeatedKey(index));
        }
        let ctx = Context::RootRotation;
        crypto::verify(
            &rotation.new_root,
            &link.sig_new,
            ctx,
            &link.bytes,
            rotation.new_suite,
        )
        .map_err(|e| signed(SignedError::Signature(e)))?;
        head.push(link.clone(), rotation.new_root, rotation.new_suite);
    }
    Ok(head)
}
