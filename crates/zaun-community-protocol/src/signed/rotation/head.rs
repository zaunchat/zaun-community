//! The result of a verified rotation chain.

use super::SignedRootRotation;
use crate::keys::PublicKey;

/// Every root key of a verified chain, `K₀` (genesis) to `Kₙ` (current), the commitment to
/// the next key each one made, and the rotations that verified. Only
/// [`super::verify_chain`] creates one.
///
/// Its size is bounded by the chain, which a verifier holds in full anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainHead {
    keys: Vec<PublicKey>,
    /// `commitments[i]`: the `next_root_hash` in force while `Kᵢ` is the root key.
    commitments: Vec<[u8; 32]>,
    links: Vec<SignedRootRotation>,
    suite: u8,
}

impl ChainHead {
    /// A chain of only the genesis key and its commitment.
    pub(super) fn genesis_only(genesis: PublicKey, genesis_next_hash: [u8; 32]) -> Self {
        let suite = genesis.suite().byte();
        Self {
            keys: vec![genesis],
            commitments: vec![genesis_next_hash],
            links: Vec::new(),
            suite,
        }
    }

    /// Appends `Kᵢ` and its commitment after rotation `i` (`link`) has been verified.
    pub(super) fn push(&mut self, link: SignedRootRotation, key: PublicKey, next: [u8; 32]) {
        self.suite = key.suite().byte();
        self.links.push(link);
        self.keys.push(key);
        self.commitments.push(next);
    }

    /// The verified rotations, in `rotation_seq` order: the full chain from the genesis key
    /// (§4.6). Store it to verify later descriptors, which embed only the latest rotation.
    #[must_use]
    pub fn links(&self) -> &[SignedRootRotation] {
        &self.links
    }

    /// `K₀`, from which (with [`Self::genesis_next_hash`]) the community id derives.
    #[must_use]
    pub fn genesis(&self) -> &PublicKey {
        &self.keys[0]
    }

    /// The genesis commitment, part of the community id.
    #[must_use]
    pub fn genesis_next_hash(&self) -> &[u8; 32] {
        &self.commitments[0]
    }

    /// Every root key, `K₀ … Kₙ`.
    #[must_use]
    pub fn keys(&self) -> &[PublicKey] {
        &self.keys
    }

    /// Whether `key` is any of `K₀ … Kₙ`.
    #[must_use]
    pub fn contains(&self, key: &PublicKey) -> bool {
        self.keys.contains(key)
    }

    /// The current root key `Kₙ`.
    #[must_use]
    pub fn key(&self) -> &PublicKey {
        &self.keys[self.keys.len() - 1]
    }

    /// The commitment in force: the `next_root_hash` the next rotation's `new_root` must
    /// match (the genesis commitment, or the last rotation's).
    #[must_use]
    pub fn next_root_hash(&self) -> &[u8; 32] {
        &self.commitments[self.commitments.len() - 1]
    }

    /// The root key after rotation `rotation_seq` (`K₀` for 0), if the chain is that long.
    #[must_use]
    pub fn key_at(&self, rotation_seq: u64) -> Option<&PublicKey> {
        usize::try_from(rotation_seq)
            .ok()
            .and_then(|i| self.keys.get(i))
    }

    /// The commitment in force after rotation `rotation_seq`, if the chain is that long.
    #[must_use]
    pub fn next_root_hash_at(&self, rotation_seq: u64) -> Option<&[u8; 32]> {
        usize::try_from(rotation_seq)
            .ok()
            .and_then(|i| self.commitments.get(i))
    }

    /// `n`: the last `rotation_seq`, 0 when never rotated.
    #[must_use]
    pub fn rotation_seq(&self) -> u64 {
        // A chain cannot outgrow memory, let alone u64.
        (self.keys.len() - 1) as u64
    }

    /// The suite of the current key.
    #[must_use]
    pub const fn suite(&self) -> u8 {
        self.suite
    }
}
