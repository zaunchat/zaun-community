//! Compiled rules per community, kept between commands. An entry is keyed on the
//! community's rule revision (`automod_revisions`), which every rule change takes the next
//! of in its own transaction: a check reads the revision, and a cached entry of another
//! revision is compiled again. A rolled-back change, an import or a purge never leaves a
//! stale entry in use.

use std::collections::HashMap;
use std::sync::Arc;

use zaun_community_protocol::ids::CommunityId;

use super::compile::Compiled;

/// Communities kept at once; past it the cache starts over.
const ENTRIES_MAX: usize = 4_096;

/// The cache, in [`crate::service::HostInfo`].
#[derive(Debug, Default)]
pub struct AutomodCache {
    entries: HashMap<CommunityId, (u64, Arc<Compiled>)>,
    compiles: u64,
}

impl AutomodCache {
    /// The rules of `c` at revision `rev`, if cached.
    pub(crate) fn get(&self, c: CommunityId, rev: u64) -> Option<Arc<Compiled>> {
        self.entries
            .get(&c)
            .filter(|(r, _)| *r == rev)
            .map(|(_, compiled)| Arc::clone(compiled))
    }

    /// Keeps `compiled` as the rules of `c` at `rev`.
    pub(crate) fn put(&mut self, c: CommunityId, rev: u64, compiled: Arc<Compiled>) {
        if self.entries.len() >= ENTRIES_MAX && !self.entries.contains_key(&c) {
            self.entries.clear();
        }
        self.compiles += 1;
        self.entries.insert(c, (rev, compiled));
    }

    /// Drops `c`'s entry (a rule change, a purge).
    pub fn forget(&mut self, c: CommunityId) {
        self.entries.remove(&c);
    }

    /// How many times rules were compiled into the cache (tests).
    #[must_use]
    pub const fn compiles(&self) -> u64 {
        self.compiles
    }
}
