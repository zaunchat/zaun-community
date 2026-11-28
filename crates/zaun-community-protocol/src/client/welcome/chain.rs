//! The rotation chain for a welcome's descriptor (§4.6).

use crate::client::WelcomeError;
use crate::signed::{CommunityDescriptor, RootRotation, SignedObject, SignedRootRotation};

/// The full chain from the genesis key: the caller's known chain, extended by the
/// descriptor's embedded latest rotation when that is the next one.
///
/// The embedded rotation is read from **unverified** bytes only to choose the chain; the
/// chain and the descriptor are then authenticated by `validate_pair` (genesis key derives
/// the community id, every rotation signed by both keys, descriptor signed by the last key).
///
/// SPEC: the descriptor carries only the latest rotation (§4.1 field 5) and the full chain
/// is served by `community.rotations`, which needs a binding (§6.4). An unbound client with
/// no stored chain therefore cannot verify a community rotated more than once; that is
/// reported as [`WelcomeError::ChainIncomplete`] rather than trusting a partial chain.
///
/// # Errors
/// [`WelcomeError::ChainIncomplete`] when the embedded rotation is beyond the next one.
pub(super) fn complete(
    descriptor_bytes: &[u8],
    known: &[SignedRootRotation],
) -> Result<Vec<SignedRootRotation>, WelcomeError> {
    let Ok(descriptor) = CommunityDescriptor::decode_unverified(descriptor_bytes) else {
        // Not decodable: `validate_pair` reports the precise error.
        return Ok(known.to_vec());
    };
    let Some(latest) = descriptor.rotations.last() else {
        return Ok(known.to_vec());
    };
    let Ok(rotation) = RootRotation::decode_unverified(&latest.bytes) else {
        return Ok(known.to_vec());
    };
    let have = known.len() as u64;
    match rotation.rotation_seq {
        seq if seq <= have => Ok(known.to_vec()),
        seq if seq == have + 1 => {
            let mut chain = known.to_vec();
            chain.push(latest.clone());
            Ok(chain)
        }
        _ => Err(WelcomeError::ChainIncomplete),
    }
}
