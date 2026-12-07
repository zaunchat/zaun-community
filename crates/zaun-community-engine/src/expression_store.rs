//! Where custom emoji and sticker images live (specification §8.16). The engine is sans-IO,
//! so the host provides an [`ExpressionStore`] (`zaun-host`: files under
//! `<simplex dir>/zaun-expressions/<community b64>/<sha3 b64>`, mode 0600); without one the
//! engine keeps them in memory ([`MemoryStore`], for tests and embedded hosts).
//!
//! An image is written before the transaction that names it commits, so a crash can leave
//! one nobody names; the first sweep after the engine opens removes those. A deleted
//! expression's image goes to `expression_trash` in its transaction, and the sweep deletes
//! the file after the commit, once no expression uses it.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use zaun_community_protocol::ids::CommunityId;

/// The image bytes of every community's expressions, by community and SHA3-256.
pub trait ExpressionStore: Send {
    /// Stores `bytes` under `sha3`; storing the same image twice is fine.
    ///
    /// # Errors
    /// I/O errors.
    fn put(&self, community: CommunityId, sha3: &[u8; 32], bytes: &[u8]) -> io::Result<()>;
    /// Up to `max` bytes of the image from `offset`, or `None` when it is not stored.
    ///
    /// # Errors
    /// I/O errors other than "not found".
    fn read(
        &self,
        community: CommunityId,
        sha3: &[u8; 32],
        offset: u64,
        max: usize,
    ) -> io::Result<Option<Vec<u8>>>;
    /// Deletes the image; one already gone is fine.
    ///
    /// # Errors
    /// Other I/O errors.
    fn remove(&self, community: CommunityId, sha3: &[u8; 32]) -> io::Result<()>;
    /// Every image stored for `community`.
    ///
    /// # Errors
    /// I/O errors.
    fn list(&self, community: CommunityId) -> io::Result<Vec<[u8; 32]>>;
}

/// The engine's store: the host's, or a [`MemoryStore`].
pub struct ExpressionSlot(pub Box<dyn ExpressionStore>);

impl Default for ExpressionSlot {
    fn default() -> Self {
        Self(Box::new(MemoryStore::default()))
    }
}

impl std::fmt::Debug for ExpressionSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExpressionSlot")
    }
}

/// Images in memory. A clone shares the images, so a test can look at what the engine kept.
/// Bounded like the files: by each community's byte quota.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore(Arc<Mutex<Images>>);

/// Images by community and SHA3-256.
type Images = HashMap<(CommunityId, [u8; 32]), Vec<u8>>;

impl MemoryStore {
    fn map(&self) -> std::sync::MutexGuard<'_, Images> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the image is stored.
    #[must_use]
    pub fn has(&self, community: CommunityId, sha3: &[u8; 32]) -> bool {
        self.map().contains_key(&(community, *sha3))
    }

    /// How many images are stored, over every community.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map().len()
    }

    /// Whether none is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map().is_empty()
    }
}

impl ExpressionStore for MemoryStore {
    fn put(&self, community: CommunityId, sha3: &[u8; 32], bytes: &[u8]) -> io::Result<()> {
        self.map().insert((community, *sha3), bytes.to_vec());
        Ok(())
    }

    fn read(
        &self,
        community: CommunityId,
        sha3: &[u8; 32],
        offset: u64,
        max: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        Ok(self.map().get(&(community, *sha3)).map(|b| {
            let start = usize::try_from(offset).unwrap_or(usize::MAX).min(b.len());
            b[start..b.len().min(start.saturating_add(max))].to_vec()
        }))
    }

    fn remove(&self, community: CommunityId, sha3: &[u8; 32]) -> io::Result<()> {
        self.map().remove(&(community, *sha3));
        Ok(())
    }

    fn list(&self, community: CommunityId) -> io::Result<Vec<[u8; 32]>> {
        Ok(self
            .map()
            .keys()
            .filter(|(c, _)| *c == community)
            .map(|(_, h)| *h)
            .collect())
    }
}

/// What expressions may cost a community (`hosting.md`, `[expressions]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionLimits {
    /// Custom emoji per community (at most 250).
    pub max_emojis: u32,
    /// Stickers per community (at most 100).
    pub max_stickers: u32,
    /// Image bytes per community, emoji and stickers together.
    pub max_bytes: u64,
}

impl Default for ExpressionLimits {
    fn default() -> Self {
        Self {
            max_emojis: 100,
            max_stickers: 50,
            max_bytes: 32 * 1024 * 1024,
        }
    }
}
