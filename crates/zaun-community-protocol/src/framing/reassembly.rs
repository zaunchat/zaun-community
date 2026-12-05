//! Bounded fragment reassembly, one per connection (§5.2).
//!
//! Memory is bounded by construction: at most [`MAX_OPEN_REASSEMBLIES`] open reassemblies
//! (or fewer, [`Reassembler::with_limits`]), each holding at most `max_frame` bytes of chunks
//! in at most [`MAX_FRAGMENTS`] slots.

use super::{FragId, Fragment};
use crate::limits::{FRAGMENT_TIMEOUT_MS, MAX_FRAGMENTS, MAX_FRAME, MAX_OPEN_REASSEMBLIES};

/// Why a reassembly (or a fragment that would start one) was discarded. A discard produces no
/// response; the sender's retry repairs it (§5.2, §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardReason {
    /// The same index arrived again with different content.
    ConflictingChunk,
    /// The same `frag_id` arrived with a different `count`.
    ConflictingCount,
    /// `count` exceeds [`MAX_FRAGMENTS`].
    TooManyFragments,
    /// The chunks received exceed `max_frame` bytes.
    TooLarge,
    /// A hand-built [`Fragment`] with `count < 2` or `index ≥ count` ([`super::classify`] never
    /// yields one); it is dropped without touching any reassembly.
    InvalidFragment,
}

/// The result of pushing one fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushed {
    /// The frame is complete: the envelope JSON text, to be parsed as an envelope.
    Complete(String),
    /// Stored; more fragments are needed.
    Pending,
    /// An identical repeat of a stored fragment; ignored.
    Duplicate,
    /// The fragment's whole reassembly was discarded.
    Discarded(DiscardReason),
}

#[derive(Debug)]
struct Open {
    id: FragId,
    started_ms: u64,
    count: usize,
    chunks: Vec<Option<String>>,
    received: usize,
    bytes: usize,
}

/// Per-connection reassembly state machine (§5.2).
#[derive(Debug)]
pub struct Reassembler {
    /// Open reassemblies in order of their first fragment's arrival (oldest first).
    open: Vec<Open>,
    max_frame: usize,
    max_open: usize,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Reassembler {
    /// A reassembler with the protocol's `max_frame` ([`MAX_FRAME`]).
    #[must_use]
    pub fn new() -> Self {
        Self::with_max_frame(MAX_FRAME)
    }

    /// A reassembler with a stricter host `max_frame` (§12); never above [`MAX_FRAME`].
    #[must_use]
    pub fn with_max_frame(max_frame: usize) -> Self {
        Self::with_limits(max_frame, MAX_OPEN_REASSEMBLIES)
    }

    /// A reassembler with a stricter `max_frame` and at most `max_open` open reassemblies
    /// (at least one, at most [`MAX_OPEN_REASSEMBLIES`]): a host gives a connection that has
    /// not bound yet less (§5.2 sets the most a receiver keeps, not the least).
    #[must_use]
    pub fn with_limits(max_frame: usize, max_open: usize) -> Self {
        let max_open = max_open.clamp(1, MAX_OPEN_REASSEMBLIES);
        Self {
            open: Vec::with_capacity(max_open),
            max_frame: max_frame.min(MAX_FRAME),
            max_open,
        }
    }

    /// Discards reassemblies whose first fragment arrived more than 60 s before `now_ms`
    /// (exactly 60 s is still accepted). Returns how many were discarded.
    pub fn expire(&mut self, now_ms: u64) -> usize {
        let before = self.open.len();
        self.open
            .retain(|o| now_ms.saturating_sub(o.started_ms) <= FRAGMENT_TIMEOUT_MS);
        before - self.open.len()
    }

    /// Pushes one fragment received at `now_ms`. Expired reassemblies are discarded first.
    pub fn push(&mut self, fragment: Fragment<'_>, now_ms: u64) -> Pushed {
        if fragment.count < 2 || fragment.index >= fragment.count {
            return Pushed::Discarded(DiscardReason::InvalidFragment);
        }
        self.expire(now_ms);
        let position = self.open.iter().position(|o| o.id == fragment.frag_id);
        if fragment.count > MAX_FRAGMENTS {
            return self.discard(position, DiscardReason::TooManyFragments);
        }
        let Some(i) = position else {
            return self.start(fragment, now_ms);
        };
        let open = &mut self.open[i];
        if open.count != fragment.count {
            return self.discard(position, DiscardReason::ConflictingCount);
        }
        match &open.chunks[fragment.index] {
            Some(stored) if stored == fragment.chunk => return Pushed::Duplicate,
            Some(_) => return self.discard(position, DiscardReason::ConflictingChunk),
            None => {}
        }
        if open.bytes + fragment.chunk.len() > self.max_frame {
            return self.discard(position, DiscardReason::TooLarge);
        }
        open.bytes += fragment.chunk.len();
        open.received += 1;
        open.chunks[fragment.index] = Some(fragment.chunk.to_owned());
        if open.received < open.count {
            return Pushed::Pending;
        }
        let done = self.open.remove(i);
        Pushed::Complete(done.chunks.into_iter().flatten().collect())
    }

    /// Number of open reassemblies (≤ [`MAX_OPEN_REASSEMBLIES`]).
    #[must_use]
    pub fn open_count(&self) -> usize {
        self.open.len()
    }

    /// Chunk bytes currently buffered (≤ `MAX_OPEN_REASSEMBLIES × max_frame`).
    #[must_use]
    pub fn buffered_bytes(&self) -> usize {
        self.open.iter().map(|o| o.bytes).sum()
    }

    /// When the oldest open reassembly's first fragment arrived.
    #[must_use]
    pub fn oldest_started(&self) -> Option<u64> {
        self.open.first().map(|o| o.started_ms)
    }

    /// Discards the oldest open reassembly; the chunk bytes it held.
    pub fn drop_oldest(&mut self) -> usize {
        if self.open.is_empty() {
            return 0;
        }
        self.open.remove(0).bytes
    }

    fn start(&mut self, fragment: Fragment<'_>, now_ms: u64) -> Pushed {
        if fragment.chunk.len() > self.max_frame {
            return Pushed::Discarded(DiscardReason::TooLarge);
        }
        if self.open.len() >= self.max_open {
            // A fifth reassembly discards the oldest (§5.2).
            self.open.remove(0);
        }
        let mut chunks = vec![None; fragment.count];
        chunks[fragment.index] = Some(fragment.chunk.to_owned());
        self.open.push(Open {
            id: fragment.frag_id,
            started_ms: now_ms,
            count: fragment.count,
            chunks,
            received: 1,
            bytes: fragment.chunk.len(),
        });
        Pushed::Pending
    }

    fn discard(&mut self, position: Option<usize>, reason: DiscardReason) -> Pushed {
        if let Some(i) = position {
            self.open.remove(i);
        }
        Pushed::Discarded(reason)
    }
}
