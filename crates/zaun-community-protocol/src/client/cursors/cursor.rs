//! One stream's cursor and the events held behind a gap.

use std::collections::BTreeMap;

use crate::envelope::EventEnvelope;
use crate::event::Event;

/// An event waiting for its turn; `event` is `None` for unknown or malformed types, which
/// only advance the cursor (§9.4).
#[derive(Debug, Clone)]
pub(in crate::client) struct Held {
    pub(in crate::client) envelope: EventEnvelope,
    pub(in crate::client) event: Option<Event>,
}

/// One stream's position: the highest contiguous sequence applied, and events held aside.
#[derive(Debug, Clone, Default)]
pub struct Cursor {
    pub(super) applied: u64,
    pub(super) held: BTreeMap<u64, Held>,
}

impl Cursor {
    /// The highest contiguous sequence applied.
    #[must_use]
    pub const fn applied(&self) -> u64 {
        self.applied
    }

    /// Events held aside behind a gap.
    #[must_use]
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Releases held events that are now contiguous, advancing the cursor.
    pub(super) fn release(&mut self) -> Vec<Held> {
        self.held = self.held.split_off(&self.applied.saturating_add(1));
        let mut ready = Vec::new();
        while let Some(next) = self.held.remove(&self.applied.saturating_add(1)) {
            self.applied = self.applied.saturating_add(1);
            ready.push(next);
        }
        ready
    }
}
