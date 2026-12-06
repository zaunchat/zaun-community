//! Root rotation and recovery with the pre-committed recovery key (§4.6).

use crate::client::BuildError;
use crate::crypto::{self, SecretKey};
use crate::keys::PublicKey;
use crate::signed::{CommunityDescriptor, RootRotation, SignedObject, SignedRootRotation};

/// A signed rotation and what the owner must keep from it.
#[derive(Debug)]
pub struct Rotated {
    /// The rotation, signed by the revealed key (the old recovery key, now the root key).
    pub link: SignedRootRotation,
    /// The new root key: the public half of the recovery secret that was passed in.
    pub new_root: PublicKey,
    /// The commitment in force after the rotation: `next_root_hash(recovery.public_key())`.
    pub next_root_hash: [u8; 32],
    /// The fresh recovery (next root) secret. Store it apart from the root key: it is the
    /// only way to rotate again, and to recover if the new root key is stolen or lost.
    pub recovery: SecretKey,
}

/// Rotates the root to the recovery key the descriptor's `next_root_hash` commits to
/// (§4.6), and makes a fresh recovery key for the next rotation.
///
/// `recovery` is the current recovery (next root) secret; it becomes the root key. The
/// retiring root key is not needed, so this is also how the owner **recovers** a lost or
/// stolen root key: publish [`super::rotated_revision`] signed by `recovery`, with the
/// delegation re-signed by it ([`super::resign_delegation`]). Verifiers take the longer
/// chain, so every descriptor of the old root dies (§4.3 rule 5).
///
/// `current` is the owner's latest descriptor; `rotation_seq` follows its latest rotation.
///
/// # Errors
/// [`BuildError::WrongRecoveryKey`] when `recovery` is not the committed key;
/// [`BuildError::Rng`]; signing errors.
pub fn rotate_root(
    current: &CommunityDescriptor,
    recovery: &SecretKey,
    now_ms: u64,
) -> Result<Rotated, BuildError> {
    let new_root = recovery.public_key();
    if crypto::next_root_hash(&new_root) != current.next_root_hash {
        return Err(BuildError::WrongRecoveryKey);
    }
    // The owner's own descriptor: its embedded rotation was signed by this owner.
    let last_seq = match current.rotations.last() {
        Some(r) => {
            RootRotation::decode_unverified(&r.bytes)
                .map_err(|e| BuildError::Signed(e.into()))?
                .rotation_seq
        }
        None => 0,
    };
    let next = SecretKey::generate().map_err(|_| BuildError::Rng)?;
    let next_root_hash = crypto::next_root_hash(&next.public_key());
    let rotation = RootRotation {
        community_id: current.community_id,
        rotation_seq: last_seq.saturating_add(1),
        old_root: current.root_public_key.clone(),
        new_root: new_root.clone(),
        next_root_hash,
        issued_at: now_ms,
    };
    Ok(Rotated {
        link: SignedRootRotation::sign(&rotation, recovery)?,
        new_root,
        next_root_hash,
        recovery: next,
    })
}

/// The next revision after `rotated`: the new root key, its commitment and
/// `rotations = [link]` (§4.1 fields 4, 6, 7). Sign it with the **new** key (the recovery
/// secret passed to [`rotate_root`]) via [`super::publish_body`], together with
/// [`super::resign_delegation`]: the delegation is verified under the current root (§4.3
/// rule 3).
#[must_use]
pub fn rotated_revision(
    current: &CommunityDescriptor,
    rotated: &Rotated,
    now_ms: u64,
) -> CommunityDescriptor {
    CommunityDescriptor {
        root_public_key: rotated.new_root.clone(),
        next_root_hash: rotated.next_root_hash,
        rotations: vec![rotated.link.clone()],
        ..super::next_revision(current, now_ms)
    }
}
