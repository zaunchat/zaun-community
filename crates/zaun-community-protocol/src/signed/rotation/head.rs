//! The result of a verified rotation chain.

use super::SignedRootRotation;
use crate::keys::PublicKey;

/// Every root key of a verified chain, `K₀` (genesis) to `Kₙ` (current), and the rotations
/// that verified. Only [`super::verify_chain`] creates one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainHead {
    keys: Vec<PublicKey>,
    links: Vec<SignedRootRotation>,
    suite: u8,
}

impl ChainHead {
    /// A chain of only the genesis key.
    pub(super) fn genesis_only(genesis: PublicKey) -> Self {
        let suite = genesis.suite().byte();
        Self {
            keys: vec![genesis],
            links: Vec::new(),
            suite,
        }
    }

    /// Appends `Kᵢ` after rotation `i` (`link`) has been verified.
    pub(super) fn push(&mut self, link: SignedRootRotation, key: PublicKey, suite: u8) {
        self.links.push(link);
        self.keys.push(key);
        self.suite = suite;
    }

    /// The verified rotations, in `rotation_seq` order: the full chain from the genesis key
    /// (§4.6). Store it to verify later descriptors, which embed only the latest rotation.
    #[must_use]
    pub fn links(&self) -> &[SignedRootRotation] {
        &self.links
    }

    /// `K₀`, from which the community id derives.
    #[must_use]
    pub fn genesis(&self) -> &PublicKey {
        &self.keys[0]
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

    /// The root key after rotation `rotation_seq` (`K₀` for 0), if the chain is that long.
    #[must_use]
    pub fn key_at(&self, rotation_seq: u64) -> Option<&PublicKey> {
        usize::try_from(rotation_seq)
            .ok()
            .and_then(|i| self.keys.get(i))
    }

    /// `n`: the last `rotation_seq`, 0 when never rotated.
    #[must_use]
    pub fn rotation_seq(&self) -> u64 {
        // A chain cannot outgrow memory, let alone u64.
        (self.keys.len() - 1) as u64
    }

    /// The suite of the current key (the last `new_suite`).
    #[must_use]
    pub const fn suite(&self) -> u8 {
        self.suite
    }
}
