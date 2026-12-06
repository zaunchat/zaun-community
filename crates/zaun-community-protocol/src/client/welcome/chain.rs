//! The rotation chain for a welcome's descriptor (§4.6).

use crate::client::WelcomeError;
use crate::signed::{SignedRootRotation, claimed_embedded_rotation};

/// The full chain from the genesis key: the caller's known chain, extended by the
/// descriptor's embedded latest rotation when that is the next one.
///
/// Only the embedded rotation (§4.1 field 7) and its `rotation_seq` are read from the
/// **unverified** bytes, at their fixed offsets, and only to choose the chain; nothing else
/// is decoded. The chain and the descriptor are then authenticated by `validate_pair`
/// (genesis key and commitment derive the community id, every rotation signed by the key
/// the previous commitment named, descriptor signed by the last key) before the descriptor
/// is decoded (§3.6).
///
/// The descriptor carries only the latest rotation (§4.1 field 7); the full chain is served
/// by `community.rotations`, bound or unbound (§8.1). A client that holds no chain, or one
/// more than a rotation behind, gets [`WelcomeError::ChainIncomplete`] rather than trusting
/// a partial chain: it fetches the chain, sets [`crate::client::SessionConfig::rotations`]
/// and says hello again.
///
/// # Errors
/// [`WelcomeError::ChainIncomplete`] when the embedded rotation is beyond the next one.
pub(super) fn complete(
    descriptor_bytes: &[u8],
    known: &[SignedRootRotation],
) -> Result<Vec<SignedRootRotation>, WelcomeError> {
    // Unreadable: `validate_pair` reports the precise error.
    let Ok(Some(latest)) = claimed_embedded_rotation(descriptor_bytes) else {
        return Ok(known.to_vec());
    };
    let Ok(seq) = latest.claimed_seq() else {
        return Ok(known.to_vec());
    };
    let have = known.len() as u64;
    match seq {
        seq if seq <= have => Ok(known.to_vec()),
        seq if seq == have + 1 => {
            let mut chain = known.to_vec();
            chain.push(latest);
            Ok(chain)
        }
        _ => Err(WelcomeError::ChainIncomplete),
    }
}
