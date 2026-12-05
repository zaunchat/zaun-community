//! The result of a verified rotation chain.

use crate::keys::PublicKey;

/// Every root key of a verified chain, `K₀` (genesis) to `Kₙ` (current). Only
/// [`super::verify_chain`] creates one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainHead {
    keys: Vec<PublicKey>,
    suite: u8,
}

impl ChainHead {
    /// A chain of only the genesis key.
    pub(super) fn genesis_only(genesis: PublicKey) -> Self {
        let suite = genesis.suite().byte();
        Self {
            keys: vec![genesis],
            suite,
        }
    }

    /// Appends `Kᵢ` after rotation `i` has been verified.
    pub(super) fn push(&mut self, key: PublicKey, suite: u8) {
        self.keys.push(key);
        self.suite = suite;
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
